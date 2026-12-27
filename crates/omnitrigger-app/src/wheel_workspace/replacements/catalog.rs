//! 一次索引所有已保存的候选。只在命中时复制动作并生成来源文字。
use super::super::Preset;
use super::*;

pub(super) struct Catalog<'a> {
    by_label: HashMap<&'a str, Vec<Saved<'a>>>,
}

struct Saved<'a> {
    order: usize,
    title: &'a str,
    action: &'a ActionSpec,
    origin: Origin<'a>,
}

enum Origin<'a> {
    Wheel {
        number: usize,
        name: &'a str,
        layout: &'a str,
        slot: usize,
    },
    Binding(u64),
}

impl Origin<'_> {
    fn description(&self) -> String {
        match self {
            Self::Wheel {
                number,
                name,
                layout,
                slot,
            } => {
                format!("轮盘 {number} · {name} · {layout} · 槽位 {slot}")
            }
            Self::Binding(id) => format!("触发器 #{id}"),
        }
    }
}

impl<'a> Catalog<'a> {
    pub(super) fn new(wheels: &'a Wheels, bindings: &'a [Binding]) -> Self {
        let mut by_label = HashMap::<&str, Vec<Saved<'a>>>::new();
        let mut order = 0;
        let mut index = |title: &'a str, action: &'a ActionSpec, origin: Origin<'a>| {
            if can_copy(action) {
                by_label.entry(title.trim()).or_default().push(Saved {
                    order,
                    title,
                    action,
                    origin,
                });
                order += 1;
            }
        };
        for (wheel_index, wheel) in wheels.wheels.iter().enumerate() {
            for (layout, slots) in layouts(wheel) {
                for (slot_index, slot) in slots.iter().enumerate() {
                    index(
                        &slot.label,
                        &slot.action,
                        Origin::Wheel {
                            number: wheel_index + 1,
                            name: &wheel.name,
                            layout: layout.unwrap_or("通用"),
                            slot: slot_index + 1,
                        },
                    );
                }
            }
        }
        for binding in bindings {
            index(
                &binding.message,
                &binding.action,
                Origin::Binding(binding.spec.id),
            );
        }
        Self { by_label }
    }

    fn matching<'b>(
        &'b self,
        group: &'b ExternalGroup,
    ) -> impl Iterator<Item = &'b Saved<'a>> + 'b {
        group
            .labels
            .iter()
            .filter_map(move |label| self.by_label.get(label.as_str()))
            .flatten()
    }

    /// 列表只关心能否使用这些动作，跳过排序、去重、复制及来源描述。
    pub(super) fn visit(&self, group: &ExternalGroup, mut f: impl FnMut(&ActionSpec)) {
        for saved in self.matching(group) {
            f(saved.action);
        }
        builtins(group, |_, action, _| f(action));
    }

    pub(super) fn choices(&self, group: &ExternalGroup) -> Vec<Candidate> {
        self.choices_up_to(group, usize::MAX).unwrap_or_default()
    }

    /// 批量页同时展示多个组。超过页面余量时整组留给单项查看，不能悄悄截断候选。
    pub(super) fn choices_up_to(
        &self,
        group: &ExternalGroup,
        limit: usize,
    ) -> Option<Vec<Candidate>> {
        // 别名集合无序。先恢复保存顺序，再按动作去重，留住最早出现的名称和来源。
        let mut matching: Vec<_> = self.matching(group).collect();
        matching.sort_unstable_by_key(|saved| saved.order);
        let mut choices = Vec::new();
        for saved in matching {
            push(
                &mut choices,
                saved.title,
                saved.action,
                matches!(saved.origin, Origin::Binding(_)),
                || saved.origin.description(),
            );
            if choices.len() > limit {
                return None;
            }
        }
        builtins(group, |label, action, origin| {
            push(&mut choices, label, action, false, || origin.into());
        });
        (choices.len() <= limit).then_some(choices)
    }
}

// 固定数量的内置动作沿用各自的别名规则，不对用户保存的名称做模糊匹配。
fn builtins(group: &ExternalGroup, mut add: impl FnMut(&str, &ActionSpec, &'static str)) {
    for (label, preset) in &WHEEL_PRESETS {
        if group.labels.contains(*label)
            || (matches!(preset, Preset::OpenSelection) && group.labels.contains("打开网页"))
        {
            add(label, &preset_action(preset), "内置预设");
        }
    }
    for verb in WHEEL_VERBS {
        let label = verb.wheel_label();
        if group.labels.contains(label) {
            add(
                label,
                &ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
                "EaClip 插件",
            );
        }
    }
    for link in chrome_links::LINKS {
        if group.labels.iter().any(|label| link.matches(label)) {
            add(link.label, &link.action(), "Chrome · 内置网页复制");
        }
    }
    let blank = chrome_links::BLANK;
    if group.labels.iter().any(|label| blank.matches(label)) {
        add(blank.label, &blank.action(), "Chrome · 内置空白页");
    }
}

fn push(
    choices: &mut Vec<Candidate>,
    label: &str,
    action: &ActionSpec,
    from_binding: bool,
    origin: impl FnOnce() -> String,
) {
    if !choices.iter().any(|choice| &choice.action == action) {
        choices.push(Candidate {
            title: label.to_owned(),
            origin: origin(),
            from_binding,
            action: action.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(labels: &[&str]) -> ExternalGroup {
        let mut source = Wheels::default().wheels.remove(0);
        let action = ActionSpec::External(ExternalAction {
            provider: "测试来源".into(),
            command: CommandAction {
                program: r"C:\example\tool.exe".into(),
                args: vec![],
                working_directory: None,
            },
            disabled_reason: None,
        });
        for (slot, label) in source.slots.iter_mut().zip(labels) {
            slot.label = (*label).into();
            slot.action = action.clone();
        }
        ReplacementScope::All.external_groups(&source).remove(0)
    }

    #[test]
    fn aliases_merge_in_source_order_and_keep_the_first_identical_action() {
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        wheel.name = "工具".into();
        wheel.slots[0].label = "乙".into();
        wheel.slots[1].label = "甲".into();
        wheel.slots[2].label = "无关".into();
        wheel.slots[3].label = "甲".into();
        wheel.slots[3].action = wheel.slots[0].action.clone();
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        wheel.app_overrides[0].slots[1].action = ActionSpec::ShowSearch;
        let mut binding = crate::settings::defaults().remove(0);
        binding.spec.id = 91;
        binding.message = " 乙 ".into();
        binding.action = wheel.slots[2].action.clone();
        let bindings = [binding];
        let catalog = Catalog::new(&wheels, &bindings);
        let choices = catalog.choices(&group(&["甲", "乙"]));
        assert_eq!(choices.len(), 4);
        assert!(!choices[0].from_binding && choices[3].from_binding);
        assert_eq!(
            catalog.choices_up_to(&group(&["甲", "乙"]), 4).as_ref(),
            Some(&choices)
        );
        assert!(catalog.choices_up_to(&group(&["甲", "乙"]), 3).is_none());
        assert_eq!(choices[0].title, "乙");
        assert_eq!(choices[0].origin, "轮盘 1 · 工具 · 通用 · 槽位 1");
        assert_eq!(choices[1].title, "甲");
        assert_eq!(choices[2].origin, "轮盘 1 · 工具 · chrome.exe · 槽位 2");
        assert_eq!(choices[3].title, " 乙 ");
        assert_eq!(choices[3].origin, "触发器 #91");
        assert_eq!(catalog.choices(&group(&["乙", "甲"])), choices);
        assert!(catalog.choices(&group(&["其他"])).is_empty());
        let mut first_slot = false;
        catalog.visit(&group(&["乙"]), |action| {
            first_slot |= std::ptr::eq(action, &wheels.wheels[0].slots[0].action);
        });
        assert!(first_slot);
    }

    #[test]
    fn builtin_aliases_do_not_broaden_saved_label_matching() {
        let mut wheels = Wheels::default();
        wheels.wheels[0].slots[0].label = "超链接md".into();
        wheels.wheels[0].slots[1].label = "打开选中网址".into();
        let catalog = Catalog::new(&wheels, &[]);
        let aliases = group(&["超链接MD", "打开网页", "网页收藏"]);
        let choices = catalog.choices(&aliases);
        assert_eq!(choices.len(), 3);
        assert!(catalog.choices_up_to(&aliases, 2).is_none());
        assert_eq!(choices[0].action, preset_action(&Preset::OpenSelection));
        assert_eq!(
            choices[1].action,
            ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage))
        );
        assert_eq!(choices[2].action, chrome_links::LINKS[1].action());
        assert_eq!(choices[2].origin, "Chrome · 内置网页复制");
        let mut visited = Vec::new();
        catalog.visit(&aliases, |action| visited.push(action.clone()));
        assert_eq!(
            visited,
            choices
                .into_iter()
                .map(|choice| choice.action)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn blank_page_is_distinct_from_new_tab_incognito_and_configured_commands() {
        use crate::browser_actions::{BrowserAction, BrowserCommand};
        let mut wheels = Wheels::default();
        let commands = [
            BrowserCommand::NewTab { url: None },
            BrowserCommand::NewTab {
                url: Some("https://example.com/".into()),
            },
            BrowserCommand::OpenIncognito,
            BrowserCommand::OpenBlank,
        ];
        for (slot, command) in wheels.wheels[0].slots.iter_mut().zip(commands) {
            slot.label = "空白页".into();
            slot.action = ActionSpec::Browser(BrowserAction {
                profile: (command == BrowserCommand::OpenBlank).then(|| "work".into()),
                command,
            });
            assert!(!can_copy(&slot.action));
        }
        let catalog = Catalog::new(&wheels, &[]);
        let blank = chrome_links::BLANK.action();
        for label in ["空白页", " 打开空白页 "] {
            let item = group(&[label]);
            let choices = catalog.choices(&item);
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].action, blank);
            assert_eq!(choices[0].origin, "Chrome · 内置空白页");
            let hint = Offer::for_group(&catalog, &item, &CompiledScenes::default(), |_| false);
            assert_eq!(hint.hint(false), "需浏览器连接器");
        }
        for label in ["新标签", "新建标签页", "无痕打开", "空白页设置"] {
            assert!(catalog
                .choices(&group(&[label]))
                .iter()
                .all(|c| c.action != blank));
        }

        // 明确保存过同一动作时只展示一次，保留最早的来源。
        wheels.wheels[0].slots[0].action = blank.clone();
        let choices = Catalog::new(&wheels, &[]).choices(&group(&["空白页"]));
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].action, blank);
        assert!(choices[0].origin.starts_with("轮盘 1"));
    }
}
