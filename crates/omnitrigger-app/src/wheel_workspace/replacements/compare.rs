//! 只展示可公开的步骤说明。比较使用原始配置，不能用省略后的描述判断相同。
use super::*;
use crate::shortcut::ShortcutAction;

fn shorten(text: String, limit: usize) -> String {
    let len = text.chars().count();
    if len <= limit {
        return text;
    }
    let head = limit / 2;
    let tail = limit - head - 1;
    let first: String = text.chars().take(head).collect();
    let last: String = text.chars().skip(len - tail).collect();
    format!("{first}…{last}")
}

pub(super) fn step_summary(step: &LocalStep) -> String {
    let keys = |codes: &[u16]| ShortcutAction::new(codes.to_vec()).display();
    let summary = match step {
        LocalStep::SendShortcut { keys: codes } => format!("快捷键 {}", keys(codes)),
        LocalStep::KeySequence {
            modifiers,
            keys: codes,
        } => {
            let held = if modifiers.is_empty() {
                String::new()
            } else {
                format!("按住 {}，", keys(modifiers))
            };
            let sequence = codes
                .iter()
                .map(|&k| keys(&[k]))
                .collect::<Vec<_>>()
                .join(" → ");
            format!("{held}依次按 {sequence}")
        }
        LocalStep::ReadWindowTitle {
            variable,
            strip_app_name,
        } => {
            let mode = if *strip_app_name {
                "去掉应用名"
            } else {
                "保留应用名"
            };
            format!("读取窗口标题（{mode}）到变量 {variable}")
        }
        LocalStep::WebSearch { url, .. } => url::Url::parse(url)
            .ok()
            .and_then(|target| target.host_str().map(|host| format!("网页搜索 · {host}")))
            .unwrap_or_else(|| step.description()),
        _ => step.description(),
    };
    shorten(summary, 48)
}

pub(super) fn compact(action: &ActionSpec) -> String {
    compact_at(action, None)
}

fn brief(step: &LocalStep) -> String {
    match step {
        LocalStep::InputText { .. } => "输入文字".into(),
        LocalStep::SetClipboard { .. } => "写入剪贴板".into(),
        LocalStep::ReadClipboard { .. } => "读取剪贴板".into(),
        LocalStep::CopySelection { .. } => "复制选中".into(),
        LocalStep::SendShortcut { keys } => ShortcutAction::new(keys.clone()).display(),
        LocalStep::KeyTap { key } => ShortcutAction::new(vec![*key]).display(),
        LocalStep::Delay { milliseconds } => format!("等待 {milliseconds} 毫秒"),
        _ => step_summary(step),
    }
}

/// 短流程直接列完。长流程在批量选择时给出该项第一处不同的步骤。
pub(super) fn compact_at(action: &ActionSpec, focus: Option<usize>) -> String {
    let ActionSpec::Local(local) = action else {
        return shorten(action_detail(action), 44);
    };
    if (2..=6).contains(&local.steps.len()) {
        let summary = local
            .steps
            .iter()
            .map(brief)
            .collect::<Vec<_>>()
            .join(" → ");
        if summary.chars().count() <= 44 {
            return summary;
        }
    }
    if let Some(index) = focus {
        return match local.steps.get(index) {
            Some(step) => format!("第 {} 步 · {}", index + 1, step_summary(step)),
            None => format!("到第 {} 步结束", local.steps.len()),
        };
    }
    match local.steps.as_slice() {
        [] => local.summary(),
        [step] => shorten(step_summary(step), 44),
        [first, middle @ .., last] => {
            let between = if middle.is_empty() {
                " → "
            } else {
                " → … → "
            };
            let first = step_summary(first);
            let last = step_summary(last);
            let budget = 44 - between.chars().count();
            let left = budget - last.chars().count().min(budget / 2);
            let right = budget - first.chars().count().min(left);
            format!("{}{between}{}", shorten(first, left), shorten(last, right))
        }
    }
}

fn first_difference(choices: &[Candidate]) -> Option<(usize, &[LocalStep], &[LocalStep])> {
    let mut locals = choices.iter().filter_map(|choice| match &choice.action {
        ActionSpec::Local(local) => Some(&local.steps),
        _ => None,
    });
    let first = locals.next()?;
    // 与同一份基准比较，所有公共前缀中最短的一个就是整组首个分歧。
    let (index, other) = locals
        .filter_map(|steps| {
            let n = first.iter().zip(steps).take_while(|(a, b)| a == b).count();
            (n < first.len().max(steps.len())).then_some((n, steps))
        })
        .min_by_key(|(n, _)| *n)?;
    Some((index, first, other))
}

pub(super) fn focus(choices: &[Candidate]) -> Option<usize> {
    first_difference(choices).map(|(index, _, _)| index)
}

fn local_difference(choices: &[Candidate]) -> Option<String> {
    let (index, first, other) = first_difference(choices)?;
    let number = index + 1;
    let (Some(a), Some(b)) = (first.get(index), other.get(index)) else {
        return Some(format!("第 {number} 步起不同，部分本地动作已结束。"));
    };
    let left = step_summary(a);
    let right = step_summary(b);
    Some(if left == right {
        format!("第 {number} 步参数不同，请按来源核对。")
    } else if matches!(
        (a, b),
        (LocalStep::WebSearch { .. }, LocalStep::WebSearch { .. })
    ) {
        format!("第 {number} 步的搜索站点不同。")
    } else if left.chars().count() + right.chars().count() <= 20 && choices.len() == 2 {
        format!("第 {number} 步不同 · {left} / {right}")
    } else {
        format!("本地动作从第 {number} 步起不同。")
    })
}

pub(super) fn difference(choices: &[Candidate]) -> Option<String> {
    let local = local_difference(choices);
    let mut sites = HashMap::new();
    let same_site = choices.iter().any(|choice| {
        let ActionSpec::Selection(search) = &choice.action else {
            return false;
        };
        sites
            .insert(search.detail(), search)
            .is_some_and(|previous| previous != search)
    });
    if same_site {
        let note = "同站点的选区搜索参数不同，请按来源核对。";
        Some(local.map_or_else(|| note.into(), |summary| format!("{summary} {note}")))
    } else {
        local
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{local_action::LocalAction, selection_actions::SelectionAction};

    fn candidate(action: ActionSpec) -> Candidate {
        Candidate {
            title: "同名".into(),
            origin: "合成来源".into(),
            from_binding: false,
            wheel_source: None,
            action,
        }
    }

    fn local(steps: Vec<LocalStep>) -> Candidate {
        candidate(ActionSpec::Local(LocalAction { version: 1, steps }))
    }

    fn wait(milliseconds: u32) -> LocalStep {
        LocalStep::Delay { milliseconds }
    }

    #[test]
    fn compact_keeps_shortcut_delay_and_search_host_without_values() {
        let shortcut = LocalStep::SendShortcut {
            keys: vec![0xa2, 0x54],
        };
        let pair = local(vec![shortcut.clone(), wait(90)]);
        assert_eq!(compact(&pair.action), "Ctrl+T → 等待 90 毫秒");
        let blank = local(vec![
            shortcut.clone(),
            wait(150),
            LocalStep::InputText {
                text: "private".into(),
            },
            LocalStep::KeyTap { key: 13 },
        ]);
        let display = compact(&blank.action);
        assert!(display.contains("Ctrl+T → 等待 150 毫秒 → 输入文字 → "));
        assert!(!display.contains("private") && !display.contains('…'));
        let search = LocalStep::WebSearch {
            url: "https://www.google.com/private?q=%s&token=private".into(),
            query: "private".into(),
        };
        let longer = local(vec![shortcut, wait(90), search]);
        assert_eq!(
            compact(&longer.action),
            "Ctrl+T → 等待 90 毫秒 → 网页搜索 · www.google.com"
        );
        for step in [
            LocalStep::InputText {
                text: "private".into(),
            },
            LocalStep::SetClipboard {
                text: "private".into(),
            },
            LocalStep::Open {
                target: r"C:\private\notes.txt".into(),
            },
        ] {
            assert!(!step_summary(&step).contains("private"));
        }
    }

    #[test]
    fn summaries_identify_sequence_modifiers_order_and_title_mode() {
        let sequence = |modifier, keys| {
            step_summary(&LocalStep::KeySequence {
                modifiers: vec![modifier],
                keys,
            })
        };
        let keys = sequence(0xa2, vec![0x4b, 0x54]);
        assert!(keys.contains("Ctrl") && keys.contains("K → T"));
        assert_ne!(keys, sequence(0xa4, vec![0x4b, 0x54]));
        assert_ne!(keys, sequence(0xa2, vec![0x54, 0x4b]));
        let long = sequence(0xa2, vec![0x2c; 16]);
        assert!(long.contains('…') && long.chars().count() <= 48);
        let title = |strip_app_name| {
            step_summary(&LocalStep::ReadWindowTitle {
                variable: "title".into(),
                strip_app_name,
            })
        };
        assert!(title(true).contains("去掉应用名"));
        assert!(title(false).contains("保留应用名"));
    }

    #[test]
    fn earliest_difference_includes_a_shorter_prefix_and_skips_other_action_types() {
        let a = local(vec![wait(1), wait(2), wait(3)]);
        let b = local(vec![wait(1), wait(2), wait(4)]);
        let c = local(vec![wait(1)]);
        let other = candidate(ActionSpec::ShowSearch);
        assert_eq!(difference(&[a.clone(), a.clone(), other.clone()]), None);
        let note = difference(&[a.clone(), b.clone()]).unwrap();
        assert!(note.contains("第 3 步") && note.contains("4 毫秒"));
        let note = difference(&[other, a, b, c]).unwrap();
        assert!(note.contains("第 2 步") && note.contains("结束"));
    }

    #[test]
    fn batch_identifies_the_first_changed_step_even_with_equal_ends() {
        let make = |delay| {
            local(vec![
                wait(10),
                wait(10),
                wait(10),
                wait(delay),
                wait(10),
                wait(10),
                wait(10),
            ])
        };
        let choices = [make(45), make(75)];
        let index = focus(&choices);
        assert_eq!(index, Some(3));
        assert_eq!(
            compact_at(&choices[0].action, index),
            "第 4 步 · 等待 45 毫秒"
        );
        assert_eq!(
            compact_at(&choices[1].action, index),
            "第 4 步 · 等待 75 毫秒"
        );
        let search = |host| {
            local(vec![LocalStep::WebSearch {
                url: format!("https://{host}.example/private?q=%s"),
                query: "private".into(),
            }])
        };
        assert_eq!(
            difference(&[search("first"), search("second")]).as_deref(),
            Some("第 1 步的搜索站点不同。")
        );
    }

    #[test]
    fn hidden_values_and_same_site_search_templates_require_origin_checks() {
        let input = |text: &str| local(vec![wait(1), LocalStep::InputText { text: text.into() }]);
        let template = |path| format!("https://example.org/{path}?private=%s");
        let web = |path| {
            local(vec![
                wait(1),
                LocalStep::WebSearch {
                    url: template(path),
                    query: "private".into(),
                },
            ])
        };
        for pair in [
            [input("private1"), input("private2")],
            [web("private1"), web("private2")],
        ] {
            let note = difference(&pair).unwrap();
            assert!(note.contains("第 2 步参数不同") && note.contains("按来源核对"));
            assert!(!note.contains("private"));
        }
        let search = |url| {
            candidate(ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
                url,
            }))
        };
        let a = search(template("private1"));
        assert_eq!(compact(&a.action), "搜索选中 · example.org");
        assert_eq!(
            difference(&[a.clone(), search("https://other.example/?q=%s".into())]),
            None
        );
        let note = difference(&[a, search(template("private2"))]).unwrap();
        assert!(note.contains("参数不同") && note.contains("按来源核对"));
        assert!(!note.contains("private"));
    }
}
