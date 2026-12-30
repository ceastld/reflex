//! 一次索引所有已保存的候选。只在命中时复制动作并生成来源文字。
use super::super::Preset;
use super::*;
use crate::selection_actions::SearchSite;
use crate::wheels::WheelPosition;
use std::borrow::Cow;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum Multiplicity {
    #[default]
    None,
    One,
    Multiple,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum PresetKind {
    Native,
    EaClip,
}

impl PresetKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Native => "内置",
            Self::EaClip => "EaClip",
        }
    }
}

pub(super) struct Catalog<'a> {
    by_label: HashMap<&'a str, Vec<Saved<'a>>>,
    // 仅筛选另存提供两种站点。普通替换和批量页沿用原来的预设及候选数。
    filter_site: Option<SearchSite>,
}

struct Saved<'a> {
    order: usize,
    title: &'a str,
    action: &'a ActionSpec,
    origin: Origin<'a>,
}

/// 展示名和槽位序号相同也可能来自另一轮盘。均分布局的方向还取决于原格数。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WheelSource {
    wheel_id: String,
    layout: Option<String>,
    slot_index: usize,
    scene: Option<String>,
    position: Option<WheelPosition>,
    implicit_count: Option<usize>,
}

enum Origin<'a> {
    Wheel {
        number: usize,
        wheel: &'a WheelDefinition,
        layout: Option<&'a str>,
        slots: &'a [WheelSlot],
        slot_index: usize,
    },
    Binding(u64),
    Builtin(&'static str),
}

impl Origin<'_> {
    fn details(&self) -> (String, Option<Box<WheelSource>>) {
        match self {
            Self::Wheel {
                number,
                wheel,
                layout,
                slots,
                slot_index,
            } => {
                let slot = &slots[*slot_index];
                let mut description = format!(
                    "轮盘 {number} · {} · {} · {}",
                    wheel.name,
                    layout.unwrap_or("通用"),
                    slot_position(*slot_index, slot)
                );
                if let Some(scene) = &slot.scene {
                    description.push_str(" · 场景 ");
                    description.push_str(scene);
                }
                let source = WheelSource {
                    wheel_id: wheel.id.clone(),
                    layout: layout.map(str::to_owned),
                    slot_index: *slot_index,
                    scene: slot.scene.clone(),
                    position: slot.position,
                    implicit_count: slot.position.is_none().then_some(slots.len()),
                };
                (description, Some(Box::new(source)))
            }
            Self::Binding(id) => (format!("触发器 #{id}"), None),
            Self::Builtin(label) => ((*label).into(), None),
        }
    }
}

impl<'a> Catalog<'a> {
    pub(super) fn new(wheels: &'a Wheels, bindings: &'a [Binding]) -> Self {
        let mut by_label = HashMap::<&str, Vec<Saved<'a>>>::new();
        let mut order = 0;
        let mut index = |title: &'a str, action: &'a ActionSpec, origin: Origin<'a>| {
            if can_copy(action)
                && !eaclip_choice(action).is_some_and(|verb| {
                    manual_choice_only(verb) && title.trim() != verb.wheel_label()
                })
            {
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
                            wheel,
                            layout,
                            slots,
                            slot_index,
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
        Self {
            by_label,
            filter_site: None,
        }
    }

    pub(super) fn for_filter(mut self, site: SearchSite) -> Self {
        self.filter_site = Some(site);
        self
    }

    fn matching<'b>(
        &'b self,
        labels: &'b HashSet<String>,
    ) -> impl Iterator<Item = &'b Saved<'a>> + 'b {
        labels
            .iter()
            .filter_map(move |label| self.by_label.get(label.as_str()))
            .flatten()
    }

    /// 只与首个动作比较。即使已确认有多种动作，也继续逐项检查可用性。
    pub(super) fn visit(
        &self,
        group: &ExternalGroup,
        mut f: impl FnMut(&ActionSpec),
    ) -> Multiplicity {
        let mut first = None;
        let mut count = Multiplicity::None;
        let mut observe = |action: Cow<'a, ActionSpec>| {
            f(action.as_ref());
            if count == Multiplicity::Multiple {
                return;
            }
            if let Some(previous) = &first {
                if previous != &action {
                    count = Multiplicity::Multiple;
                }
            } else {
                first = Some(action);
                count = Multiplicity::One;
            }
        };
        for saved in self.matching(&group.labels) {
            observe(Cow::Borrowed(saved.action));
        }
        builtins(&group.labels, self.filter_site.is_some(), |_, action, _| {
            observe(Cow::Owned(action))
        });
        count
    }

    pub(super) fn choices(&self, group: &ExternalGroup) -> Vec<Candidate> {
        self.choices_up_to(group, usize::MAX).unwrap_or_default()
    }

    /// 单格清单不继承同组其他格子的别名，也不为渲染复制旧命令。
    pub(super) fn has_choice_for_label(&self, label: &str) -> bool {
        let label = label.trim();
        if self.by_label.contains_key(label) {
            return true;
        }
        let mut found = false;
        builtins(
            &HashSet::from([label.to_owned()]),
            self.filter_site.is_some(),
            |_, _, _| found = true,
        );
        found
    }

    /// 同组有多个名称时交给逐格选择。沿用列表去重后的来源，保存时仍能复核。
    pub(super) fn preset_choice(
        &self,
        kind: PresetKind,
        group: &ExternalGroup,
        limit: usize,
    ) -> Option<Candidate> {
        if group.labels.len() != 1 {
            return None;
        }
        let label = group.labels.iter().next()?;
        let action = preset_target(kind, label, self.filter_site)?;
        self.choices_up_to(group, limit)?
            .into_iter()
            .find(|choice| choice.action == action)
    }

    /// 批量页同时展示多个组。超过页面余量时整组留给单项查看，不能悄悄截断候选。
    pub(super) fn choices_up_to(
        &self,
        group: &ExternalGroup,
        limit: usize,
    ) -> Option<Vec<Candidate>> {
        self.for_labels(&group.labels, limit)
    }

    /// 格数提示只需目标动作。只有同名候选可能超限时才构造去重列表。
    pub(super) fn preset_hint(
        &self,
        kind: PresetKind,
        label: &str,
        limit: usize,
    ) -> Option<ActionSpec> {
        let action = preset_target(kind, label, self.filter_site)?;
        let saved = self.by_label.get(label).map_or(0, Vec::len);
        let extra = usize::from(self.filter_site.is_some());
        if saved + WHEEL_PRESETS.len() + WHEEL_VERBS.len() + chrome_links::LINKS.len() + 1 + extra
            > limit
        {
            self.for_labels(&HashSet::from([label.to_owned()]), limit)?;
        }
        Some(action)
    }

    fn for_labels(&self, labels: &HashSet<String>, limit: usize) -> Option<Vec<Candidate>> {
        // 别名集合无序。先恢复保存顺序，再按动作去重，留住最早出现的名称和来源。
        let mut matching: Vec<_> = self.matching(labels).collect();
        matching.sort_unstable_by_key(|saved| saved.order);
        let mut choices = Vec::new();
        for saved in matching {
            push(&mut choices, saved.title, saved.action, &saved.origin);
            if choices.len() > limit {
                return None;
            }
        }
        builtins(
            labels,
            self.filter_site.is_some(),
            |label, action, origin| {
                push(&mut choices, label, &action, &Origin::Builtin(origin));
            },
        );
        (choices.len() <= limit).then_some(choices)
    }
}

type Builtin = (&'static str, ActionSpec, &'static str);

fn preset_target(kind: PresetKind, label: &str, site: Option<SearchSite>) -> Option<ActionSpec> {
    match kind {
        PresetKind::Native => {
            let action = native_action(label)?;
            match (site, &action) {
                (Some(site), ActionSpec::Selection(selection))
                    if SearchSite::of(selection).is_some() =>
                {
                    Some(ActionSpec::Selection(site.action()))
                }
                _ => Some(action),
            }
        }
        PresetKind::EaClip => unique_action(eaclip_actions(|name| name == label, preset_verb)),
    }
}

fn presets(contains: impl Fn(&str) -> bool) -> impl Iterator<Item = Builtin> {
    WHEEL_PRESETS
        .into_iter()
        .filter(move |(label, preset)| {
            contains(label) || (matches!(preset, Preset::OpenSelection) && contains("打开网页"))
        })
        .map(|(label, preset)| (label, preset_action(&preset), "内置预设"))
}

fn chrome_actions(
    matches: impl Fn(&chrome_links::PageChoice) -> bool,
) -> impl Iterator<Item = Builtin> {
    chrome_links::LINKS
        .into_iter()
        .map(|link| (link, "Chrome · 内置网页复制"))
        .chain([(chrome_links::BLANK, "Chrome · 内置空白页")])
        .filter(move |(choice, _)| matches(choice))
        .map(|(choice, origin)| (choice.label, choice.action(), origin))
}

/// 只按单格名称识别内置动作。若别名指向不同动作，不替用户决定。
pub(super) fn native_action(label: &str) -> Option<ActionSpec> {
    let label = label.trim();
    unique_action(
        presets(|name| name == label).chain(chrome_actions(|choice| choice.matches(label))),
    )
}

fn unique_action(entries: impl Iterator<Item = Builtin>) -> Option<ActionSpec> {
    let mut actions = entries.map(|(_, action, _)| action);
    let first = actions.next()?;
    actions.all(|action| action == first).then_some(first)
}

fn eaclip_actions(
    contains: impl Fn(&str) -> bool,
    allowed: fn(Verb) -> bool,
) -> impl Iterator<Item = Builtin> {
    WHEEL_VERBS
        .into_iter()
        .filter(move |verb| allowed(*verb) && contains(verb.wheel_label()))
        .map(|verb| {
            (
                verb.wheel_label(),
                ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
                "EaClip 插件",
            )
        })
}

// 全量列表按预设、EaClip、Chrome 的顺序展示。手选额外开放需要用户判断用途的动作。
fn builtins(
    labels: &HashSet<String>,
    filtered: bool,
    mut add: impl FnMut(&str, ActionSpec, &'static str),
) {
    let mut include_search = false;
    for (label, action, origin) in presets(|name| labels.contains(name)) {
        include_search |= filtered
            && matches!(&action, ActionSpec::Selection(selection) if SearchSite::of(selection).is_some());
        add(label, action, origin);
    }
    for (label, action, origin) in eaclip_actions(|name| labels.contains(name), replacement_verb) {
        add(label, action, origin);
    }
    for (label, action, origin) in
        chrome_actions(|choice| labels.iter().any(|name| choice.matches(name)))
    {
        add(label, action, origin);
    }
    if include_search {
        let action = SearchSite::GoogleHk.action();
        add(action.label(), ActionSpec::Selection(action), "内置预设");
    }
}

fn push(choices: &mut Vec<Candidate>, label: &str, action: &ActionSpec, source: &Origin<'_>) {
    if !choices.iter().any(|choice| &choice.action == action) {
        let (origin, wheel_source) = source.details();
        choices.push(Candidate {
            title: label.to_owned(),
            origin,
            from_binding: matches!(source, Origin::Binding(_)),
            wheel_source,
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
    fn wheel_edit_preset_never_retargets_settings_by_name() {
        assert_eq!(native_action("编辑轮盘"), Some(ActionSpec::EditWheel {}));
        for name in ["设置菜单", "打开设置", "Windows 设置", "编辑当前应用"] {
            assert!(native_action(name).is_none());
        }
    }

    #[test]
    fn native_actions_share_preset_and_chrome_aliases_but_exclude_plugins_and_incognito() {
        for (name, preset) in WHEEL_PRESETS {
            assert_eq!(native_action(name), Some(preset_action(&preset)), "{name}");
        }
        assert_eq!(
            native_action(" 打开网页 "),
            Some(preset_action(&Preset::OpenSelection))
        );
        for choice in chrome_links::LINKS.into_iter().chain([chrome_links::BLANK]) {
            for label in std::iter::once(choice.label).chain(choice.aliases.iter().copied()) {
                let alias = format!(" {} ", label.to_ascii_uppercase());
                assert_eq!(native_action(&alias), Some(choice.action()), "{alias}");
            }
        }
        for verb in WHEEL_VERBS {
            assert_eq!(native_action(verb.wheel_label()), None);
        }
        let incognito = chrome_links::INCOGNITO;
        for label in std::iter::once(incognito.label).chain(incognito.aliases.iter().copied()) {
            assert_eq!(native_action(label), None, "{label}");
        }
        for label in ["", "设置菜单", "书签", "空白页设置", "复制全部"] {
            assert_eq!(native_action(label), None, "{label}");
        }
    }

    #[test]
    fn native_choice_matches_the_whole_action_and_respects_the_group_limit() {
        use crate::selection_actions::SelectionAction;
        let mut wheels = Wheels::default();
        let slot = &mut wheels.wheels[0].slots[0];
        slot.label = "搜索选中".into();
        slot.action = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
            url: "https://custom.example.test/?q=%s".into(),
        });
        let catalog = Catalog::new(&wheels, &[]);
        let item = group(&["搜索选中", " 搜索选中 "]);
        let choices = catalog.choices(&item);
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[1].action, preset_action(&Preset::SearchSelection));
        assert_eq!(
            catalog.preset_choice(PresetKind::Native, &item, 2).as_ref(),
            Some(&choices[1])
        );
        assert!(catalog
            .preset_choice(PresetKind::Native, &item, 1)
            .is_none());
        for limit in [0, 1, 2, 192] {
            assert_eq!(
                catalog.preset_hint(PresetKind::Native, "搜索选中", limit),
                catalog
                    .preset_choice(PresetKind::Native, &item, limit)
                    .map(|choice| choice.action)
            );
        }

        // 两个名称即使对应同一个内置动作，也要逐格判断。
        let aliases = group(&["空白页", "打开空白页"]);
        assert_eq!(catalog.choices(&aliases).len(), 1);
        assert!(catalog
            .preset_choice(PresetKind::Native, &aliases, 2)
            .is_none());
        let plugin = group(&["文件菜单"]);
        assert_eq!(catalog.choices(&plugin).len(), 1);
        assert!(catalog
            .preset_choice(PresetKind::Native, &plugin, 2)
            .is_none());
    }

    #[test]
    fn native_choice_preserves_the_canonical_wheel_or_binding_source() {
        let mut wheels = Wheels::default();
        let mut bindings = [crate::settings::defaults().remove(0)];
        bindings[0].message = "获取网址".into();
        bindings[0].action = chrome_links::LINKS[0].action();
        let item = group(&["获取网址"]);
        let catalog = Catalog::new(&wheels, &bindings);
        let choice = catalog.preset_choice(PresetKind::Native, &item, 1).unwrap();
        assert!(choice.from_binding);
        assert_eq!(catalog.choices(&item), [choice]);

        wheels.wheels[0].slots[0].label = bindings[0].message.clone();
        wheels.wheels[0].slots[0].action = bindings[0].action.clone();
        let catalog = Catalog::new(&wheels, &bindings);
        let choice = catalog.preset_choice(PresetKind::Native, &item, 1).unwrap();
        assert!(!choice.from_binding);
        assert!(choice.wheel_source.is_some());
        assert_eq!(catalog.choices(&item), [choice]);
        assert!(catalog
            .preset_choice(PresetKind::Native, &item, 0)
            .is_none());
    }

    #[test]
    fn visit_counts_the_same_wheel_binding_and_builtin_action_once() {
        let mut wheels = Wheels::default();
        let slot = &mut wheels.wheels[0].slots[0];
        slot.label = "自定入口".into();
        slot.action = chrome_links::BLANK.action();
        let mut bindings = [crate::settings::defaults().remove(0)];
        bindings[0].message = slot.label.clone();
        bindings[0].action = chrome_links::BLANK.action();
        let catalog = Catalog::new(&wheels, &bindings);
        let aliases = group(&["自定入口", "about:blank"]);
        let mut visits = 0;
        let count = catalog.visit(&aliases, |action| {
            assert_eq!(action, &bindings[0].action);
            match visits {
                0 => assert!(std::ptr::eq(action, &wheels.wheels[0].slots[0].action)),
                1 => assert!(std::ptr::eq(action, &bindings[0].action)),
                _ => {}
            }
            visits += 1;
        });
        assert_eq!(visits, 3);
        assert_eq!(count, Multiplicity::One);
        assert_eq!(catalog.choices(&aliases).len(), 1);
        assert!(catalog
            .preset_choice(PresetKind::Native, &group(&["自定入口"]), 1)
            .is_none());
        let missing = group(&["没有匹配动作"]);
        assert_eq!(
            catalog.visit(&missing, |_| panic!("没有候选时不应回调")),
            Multiplicity::None
        );
        assert!(catalog.choices(&missing).is_empty());
    }

    #[test]
    fn visit_distinguishes_search_parameters_and_keeps_visiting_after_the_second() {
        use crate::selection_actions::SelectionAction;
        let mut wheels = Wheels::default();
        for (slot, host) in wheels.wheels[0].slots.iter_mut().zip(["a", "b", "a"]) {
            slot.label = "自定搜索".into();
            slot.action = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
                url: format!("https://{host}.example.test/?q=%s"),
            });
        }
        let catalog = Catalog::new(&wheels, &[]);
        let item = group(&["自定搜索"]);
        let mut visits = 0;
        let count = catalog.visit(&item, |action| {
            assert!(std::ptr::eq(action, &wheels.wheels[0].slots[visits].action));
            visits += 1;
        });
        assert_eq!(visits, 3);
        assert_eq!(count, Multiplicity::Multiple);
        assert_eq!(catalog.choices(&item).len(), 2);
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
        let first = choices[0].wheel_source.as_deref().unwrap();
        assert_eq!(first.wheel_id, wheels.wheels[0].id);
        assert_eq!(first.layout, None);
        assert_eq!(first.slot_index, 0);
        assert_eq!(choices[1].title, "甲");
        assert_eq!(choices[2].origin, "轮盘 1 · 工具 · chrome.exe · 槽位 2");
        let app = choices[2].wheel_source.as_deref().unwrap();
        assert_eq!(app.layout.as_deref(), Some("chrome.exe"));
        assert_eq!(app.slot_index, 1);
        assert_eq!(choices[3].title, " 乙 ");
        assert_eq!(choices[3].origin, "触发器 #91");
        assert!(choices[3].wheel_source.is_none());
        assert_eq!(catalog.choices(&group(&["乙", "甲"])), choices);
        assert!(catalog.choices(&group(&["其他"])).is_empty());
        let mut first_slot = false;
        catalog.visit(&group(&["乙"]), |action| {
            first_slot |= std::ptr::eq(action, &wheels.wheels[0].slots[0].action);
        });
        assert!(first_slot);
    }

    #[test]
    fn review_rejects_a_reused_wheel_name_changed_scene_or_moved_source_slot() {
        let mut wheels = Wheels::default();
        let target = &mut wheels.wheels[0].slots[0];
        target.label = "自定入口".into();
        target.action = super::super::tests::external("lookup", None);
        let mut source = Wheels::default().wheels.remove(0);
        source.id = "source".into();
        source.name = "工具".into();
        crate::wheel_workspace::position_slots(&mut source.slots);
        source.slots[0].label = target.label.clone();
        source.slots[0].scene = Some("work".into());
        source.slots[0].action = ActionSpec::ShowSearch;
        wheels.wheels.push(source);
        let group = ReplacementScope::All
            .external_groups(&wheels.wheels[0])
            .remove(0);
        let choice = Catalog::new(&wheels, &[]).choices(&group).remove(0);
        assert_eq!(
            choice.origin,
            format!(
                "轮盘 2 · 工具 · 通用 · 内圈 1/{} · 场景 work",
                wheels.wheels[1].slots.len()
            )
        );
        let review = Review {
            wheel: wheels.wheels[0].clone(),
            group,
            choice: Some(choice),
        };
        let mut renamed = wheels.clone();
        renamed.wheels[1].id = "another".into();
        let mut scoped = wheels.clone();
        scoped.wheels[1].slots[0].scene = Some("other".into());
        let mut moved = wheels.clone();
        moved.wheels[1].slots[0].position.as_mut().unwrap().ring = 1;
        for mut stale in [renamed, scoped, moved] {
            let before = stale.clone();
            assert!(review.apply(&mut stale, 0, &[], |_| None).is_err());
            assert_eq!(stale, before);
        }
        assert_eq!(review.apply(&mut wheels, 0, &[], |_| None), Ok(1));
        assert_eq!(wheels.wheels[0].slots[0].action, ActionSpec::ShowSearch);
    }

    #[test]
    fn identical_display_text_distinguishes_shared_layout_and_implicit_geometry() {
        let mut wheels = Wheels::default();
        wheels.wheels[0].slots[1].label = "自定入口".into();
        wheels.wheels[0]
            .copy_layout_to_application(None, "通用")
            .unwrap();
        let item = group(&["自定入口"]);
        let candidate = |wheels: &Wheels| {
            let mut choices = Catalog::new(wheels, &[]).choices(&item);
            assert_eq!(choices.len(), 1);
            choices.remove(0)
        };
        let shared = candidate(&wheels);
        let mut resized = wheels.clone();
        resized.wheels[0].slots.pop();
        wheels.wheels[0].slots[1].label = "另一个入口".into();
        for changed in [candidate(&resized), candidate(&wheels)] {
            assert_eq!(shared.origin, changed.origin);
            assert_eq!(shared.action, changed.action);
            assert_ne!(shared, changed);
        }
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
        assert!(choices.iter().all(|choice| choice.wheel_source.is_none()));
        let mut visited = Vec::new();
        let count = catalog.visit(&aliases, |action| visited.push(action.clone()));
        assert_eq!(count, Multiplicity::Multiple);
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
