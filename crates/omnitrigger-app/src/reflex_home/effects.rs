//! 确认页只展示方案里的参数，不读取剪贴板、窗口或浏览器内容。
use crate::{
    browser_actions::BrowserCommand,
    local_action::{expand_template, LocalStep, MAX_OPEN_URLS},
    settings::ActionSpec,
    shortcut::ShortcutAction,
};

const PREVIEW_CHARS: usize = 100;

/// 保留换行、制表符和不可见控制字符的转义，避免内容看起来像下一步。
fn quoted(value: &str) -> String {
    let mut chars = value.chars();
    let prefix: String = chars.by_ref().take(PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix:?}…（已截断，点“查看参数”看全文）")
    } else {
        format!("{prefix:?}")
    }
}

fn template(value: &str) -> String {
    // 不在每次重绘时展开整段长文本。
    if value.chars().nth(PREVIEW_CHARS).is_some() {
        return format!("模板 {}", quoted(value));
    }
    // 静态文字按运行时规则还原 $$。动态模板保留变量引用，不猜测运行时值。
    match expand_template(value, &Default::default()) {
        Ok(text) => quoted(&text),
        Err(_) => format!("模板 {}", quoted(value)),
    }
}

fn local(step: &LocalStep, previous: &[LocalStep]) -> String {
    // 单独引用前一步的输出时，直接说明数据来自哪一步。组合模板仍显示原文。
    let display = |value: &str| {
        for (index, prior) in previous.iter().enumerate().rev() {
            let (name, source) = match prior {
                LocalStep::ReadWindowTitle { variable, .. } => (variable, "窗口标题"),
                LocalStep::ReadClipboard { variable } => (variable, "剪贴板文字"),
                LocalStep::CopySelection { variable } => (variable, "选中文字"),
                LocalStep::SetVariable { name, .. } => (name, "文字"),
                _ => continue,
            };
            if value == format!("${{{name}}}") {
                return format!("第 {} 步得到的{source}", index + 1);
            }
        }
        template(value)
    };
    match step {
        LocalStep::SendShortcut { .. } | LocalStep::KeyTap { .. } | LocalStep::Delay { .. } => {
            step.description()
        }
        LocalStep::KeySequence { modifiers, keys } => {
            let keys = keys
                .iter()
                .map(|key| ShortcutAction::new(vec![*key]).display())
                .collect::<Vec<_>>()
                .join("、");
            if modifiers.is_empty() {
                format!("依次点按 {keys}")
            } else {
                let held = ShortcutAction::new(modifiers.clone()).display();
                format!("按住 {held}，依次点按 {keys} 后松开 {held}")
            }
        }
        LocalStep::InputText { text } => format!("输入 {}，换行会发送回车", display(text)),
        LocalStep::SetClipboard { text } => format!("用{}替换剪贴板内容", display(text)),
        LocalStep::ReadClipboard { variable } => format!("读取剪贴板文字（{variable}）"),
        LocalStep::SetVariable { name, value } => format!("将变量 {name} 设为 {}", display(value)),
        LocalStep::Open { target } => format!("用系统默认程序打开 {}", display(target)),
        LocalStep::CopySelection { variable } => {
            format!("按 Ctrl+C 复制选中文字（{variable}），复制结果保留在剪贴板")
        }
        LocalStep::ReadWindowTitle {
            variable,
            strip_app_name,
        } => {
            let strip = if *strip_app_name {
                "，去掉末尾的应用名"
            } else {
                ""
            };
            format!("读取原窗口标题{strip}（{variable}）")
        }
        LocalStep::OpenUrls { text } => format!(
            "从 {} 提取网址，去重后依次打开，最多 {MAX_OPEN_URLS} 个",
            display(text)
        ),
        LocalStep::WebSearch { url, query } => format!(
            "将{}去掉首尾空白，取前 128 个字符，作为搜索词发往 {}",
            display(query),
            quoted(url)
        ),
    }
}

pub(super) fn steps(action: &ActionSpec) -> Vec<String> {
    match action {
        ActionSpec::Selection(action) => vec![action.description()],
        ActionSpec::Local(action) => action
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| local(step, &action.steps[..i]))
            .collect(),
        ActionSpec::Browser(action) => {
            if action.command == BrowserCommand::OpenBlank {
                return vec![
                    action.description().into(),
                    "需启用浏览器连接器，自动查找唯一获得焦点的 Chrome 普通窗口。".into(),
                ];
            }
            if action.command == BrowserCommand::OpenIncognito {
                let source = match &action.profile {
                    Some(profile) => format!(
                        "需启用浏览器连接器，前台 Chrome 窗口须属于配置 {}。",
                        quoted(profile)
                    ),
                    None => "需启用浏览器连接器，自动从已连接的 Chrome 配置中确定唯一的前台窗口。"
                        .into(),
                };
                return vec![
                    action.description().into(),
                    source,
                    "已在无痕窗口时不重复打开。允许扩展访问无痕模式后可复用已有窗口。".into(),
                ];
            }
            let effect = match &action.command {
                BrowserCommand::Call { .. } => return Vec::new(),
                BrowserCommand::NewTab { url: Some(url) } => {
                    format!("在 Chrome 新标签页打开 {}", quoted(url))
                }
                BrowserCommand::NewTab { url: None } => "打开 Chrome 默认新标签页".into(),
                _ => action.description().into(),
            };
            let requirement = match &action.profile {
                Some(profile) => {
                    format!("需启用浏览器连接器并连接 Chrome 配置 {}", quoted(profile))
                }
                None => "需启用浏览器连接器，且只能有一个已连接的 Chrome 配置".into(),
            };
            vec![effect, requirement]
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{browser_actions::BrowserAction, local_action::LocalAction};

    #[test]
    fn show_order_side_effects_and_dynamic_inputs_without_resolving_them() {
        let lines = steps(&ActionSpec::Local(LocalAction {
            version: 1,
            steps: vec![
                LocalStep::KeySequence {
                    modifiers: vec![162],
                    keys: vec![75, 75, 90],
                },
                LocalStep::CopySelection {
                    variable: "word".into(),
                },
                LocalStep::WebSearch {
                    url: "https://example.org/?q=%s".into(),
                    query: "${word}".into(),
                },
            ],
        }));
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("按住 Ctrl，依次点按 K、K、Z"));
        assert!(lines[1].contains("选中文字") && lines[1].contains("剪贴板"));
        assert!(
            lines[2].contains("第 2 步得到的选中文字")
                && lines[2].contains("https://example.org/?q=%s")
        );
    }

    #[test]
    fn text_previews_escape_line_breaks_decode_dollars_and_mark_truncation() {
        assert_eq!(template("$$10\n下一行"), r#""$10\n下一行""#);
        let preview = quoted(&"中".repeat(101));
        assert_eq!(preview.matches('中').count(), 100);
        assert!(preview.contains("查看参数"));
    }

    #[test]
    fn incognito_review_distinguishes_foreground_detection_from_a_fixed_profile() {
        let preview = |profile| {
            steps(&ActionSpec::Browser(BrowserAction {
                command: BrowserCommand::OpenIncognito,
                profile,
            }))
            .join(" ")
        };
        let automatic = preview(None);
        assert!(automatic.contains("保留原标签页"));
        assert!(automatic.contains("唯一的前台窗口"));
        assert!(automatic.contains("允许扩展访问无痕模式"));
        assert!(!automatic.contains("剪贴板"));
        let named = preview(Some("work".into()));
        assert!(named.contains("work") && named.contains("连接器"));
        assert!(!named.contains("自动"));
    }

    #[test]
    fn browser_previews_show_the_destination_and_profile_or_defer_to_full_parameters() {
        let preview =
            |command, profile| steps(&ActionSpec::Browser(BrowserAction { command, profile }));
        let default = preview(BrowserCommand::NewTab { url: None }, None);
        assert!(default[0].contains("默认新标签页"));
        assert!(default[1].contains("只能有一个"));
        let named = preview(
            BrowserCommand::NewTab {
                url: Some("https://example.org".into()),
            },
            Some("work".into()),
        );
        assert!(named[0].contains("https://example.org"));
        assert!(named[1].contains("work") && named[1].contains("连接器"));
        assert!(preview(
            BrowserCommand::Call {
                method: "tabs.query".into(),
                args: vec![]
            },
            None
        )
        .is_empty());
        assert!(steps(&ActionSpec::Notification).is_empty());
    }
}
