//! 列表按实际动作区分候选。筛选只改变列表，不改变批量替换或另存副本的范围。
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum ListFilter {
    #[default]
    All,
    Matched,
    Multiple,
}

impl ListFilter {
    pub(super) fn includes(self, offer: &Offer) -> bool {
        match self {
            Self::All => true,
            Self::Matched => offer.matched,
            Self::Multiple => offer.preview.multiple(),
        }
    }

    pub(super) fn scroll_id(self, all_layouts: bool) -> &'static str {
        match (all_layouts, self) {
            (true, Self::Multiple) => "wheel-external-all-multiple",
            (true, Self::Matched) => "wheel-external-all-matches",
            (true, Self::All) => "wheel-external-all",
            (false, Self::Multiple) => "wheel-external-multiple",
            (false, Self::Matched) => "wheel-external-matches",
            (false, Self::All) => "wheel-external-list",
        }
    }
}

#[derive(Default)]
pub(super) struct Preview {
    pub(super) count: Multiplicity,
    kinds: Vec<&'static str>,
    first_action: Option<String>,
}

impl Preview {
    pub(super) fn for_group(
        catalog: &Catalog<'_>,
        group: &ExternalGroup,
        mut visit: impl FnMut(&ActionSpec),
    ) -> Self {
        let mut kinds = Vec::new();
        let mut first_action = None;
        let count = catalog.visit(group, |action| {
            visit(action);
            if first_action.is_none() {
                first_action = Some(if matches!(action, ActionSpec::Local(_)) {
                    format!("本地步骤 · {}", compare::compact(action))
                } else {
                    compare::compact(action)
                });
            }
            let kind = match action {
                ActionSpec::SendShortcut(_) => "快捷键",
                ActionSpec::Local(_) => "本地步骤",
                ActionSpec::Selection(_) => "选区操作",
                ActionSpec::Browser(_) => "Chrome",
                ActionSpec::Plugin(_) => "EaClip",
                ActionSpec::Window(_) => "窗口操作",
                ActionSpec::AdjustSystem(_) => "系统调节",
                ActionSpec::ShowSearch => "快速搜索",
                ActionSpec::EditWheel {} => "轮盘编辑",
                _ => "其他操作",
            };
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        });
        // 别名由无序集合提供。概览只列类型，不代表选用顺序。
        kinds.sort_unstable();
        Self {
            count,
            kinds,
            first_action,
        }
    }

    pub(super) fn multiple(&self) -> bool {
        self.count == Multiplicity::Multiple
    }

    fn summary(&self) -> Option<String> {
        match self.count {
            Multiplicity::None => None,
            Multiplicity::One => Some(format!("候选 · {}", self.first_action.as_deref()?)),
            Multiplicity::Multiple => Some(format!("多种候选 · {}", self.kinds.join(" / "))),
        }
    }

    pub(super) fn note(&self) -> Option<Div> {
        Some(
            caption(self.summary()?)
                .w_full()
                .when(self.multiple(), |el| el.text_color(rgb(theme::ACCENT_2))),
        )
    }
}

impl ExternalGroup {
    pub(super) fn source_hint(&self, wheel: &WheelDefinition) -> String {
        let layouts = self.layouts.join("、");
        let [cell] = self.cells.as_slice() else {
            return format!("{} · {layouts}", self.provider());
        };
        if let Some((_, slot)) = cell.get(wheel) {
            return format!(
                "{layouts} · {} · {}",
                slot_position(cell.slot, slot),
                self.provider()
            );
        }
        format!("{} · {layouts}", self.provider())
    }
}

/// 每个候选的来源和实际动作仍在卡片中展示，不把页面序号用作选择标识。
pub(super) fn comparison(choices: &[Candidate]) -> Option<Div> {
    if let [choice] = choices {
        return (choice.from_binding || choice.wheel_source.is_some())
            .then(|| caption("同名动作来自已有配置，请核对实际操作。").w_full());
    }
    (choices.len() > 1).then(|| {
        let note = compare::difference(choices).unwrap_or_else(|| "请核对操作和来源。".into());
        caption(format!("{} 种候选 · {note}", choices.len()))
            .w_full()
            .text_color(rgb(theme::ACCENT_2))
    })
}

impl Workspace {
    pub(super) fn external_filters(
        &self,
        selected: ListFilter,
        multiple: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut filters = theme::segments();
        for (id, label, filter) in [
            ("external-filter-all", "全部".into(), ListFilter::All),
            (
                "external-filter-matched",
                "有候选".into(),
                ListFilter::Matched,
            ),
            (
                "external-filter-multiple",
                format!("多种候选 {multiple}"),
                ListFilter::Multiple,
            ),
        ] {
            filters = filters.child(
                theme::segment(id, label, filter == selected)
                    .px(px(4.))
                    .flex_1()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(panel) = this
                            .wheel_replacements
                            .as_mut()
                            .filter(|panel| panel.filter != filter)
                        {
                            panel.filter = filter;
                            this.reset_external_scroll();
                            cx.notify();
                        }
                    })),
            );
        }
        filters
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_distinguish_multiple_choices_even_when_not_all_are_available() {
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        for (slot, label) in wheel
            .slots
            .iter_mut()
            .zip(["空白页", "获取网址", "未匹配动作"])
        {
            slot.label = label.into();
            slot.action = super::super::tests::external(label, None);
        }
        let mut source = Wheels::default().wheels.remove(0);
        source.id = "other".into();
        source.slots[0].label = "空白页".into();
        source.slots[0].action = ActionSpec::ShowSearch;
        source.slots[1].label = "获取网址".into();
        source.slots[1].action = chrome_links::LINKS[0].action();
        wheels.wheels.push(source);
        let groups = ReplacementScope::Current(None).external_groups(&wheels.wheels[0]);
        let catalog = Catalog::new(&wheels, &[]);
        let scenes = CompiledScenes::default();
        let offers: Vec<_> = groups
            .iter()
            .map(|group| {
                Offer::for_group(&catalog, group, &scenes, |action| {
                    !chrome_links::uses_connector(action)
                })
            })
            .collect();
        let counts = |filter: ListFilter| offers.iter().filter(|o| filter.includes(o)).count();
        assert_eq!(counts(ListFilter::All), 3);
        assert_eq!(counts(ListFilter::Matched), 2);
        assert_eq!(counts(ListFilter::Multiple), 1);
        assert_eq!(offers[0].preview.kinds, ["Chrome", "快速搜索"]);
        assert_eq!(
            offers[0].preview.summary().as_deref(),
            Some("多种候选 · Chrome / 快速搜索")
        );
        assert!(offers[0].available);
        assert_eq!(offers[1].preview.count, Multiplicity::One);
        assert_eq!(offers[1].hint(false), "需浏览器连接器");
        assert_eq!(offers[2].hint(false), "无候选");
        assert_eq!(offers[2].preview.summary(), None);
        let blocked = Offer::for_group(&catalog, &groups[0], &scenes, |_| false);
        assert!(!blocked.available && ListFilter::Multiple.includes(&blocked));
        for (offer, group) in offers.iter().zip(&groups) {
            let choices = catalog.choices(group);
            assert_eq!(offer.matched, !choices.is_empty());
            assert_eq!(offer.preview.multiple(), choices.len() > 1);
        }
    }

    #[test]
    fn one_saved_action_shows_its_actual_shortcut_before_selection() {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots[0].label = "设置菜单".into();
        wheel.slots[0].action = super::super::tests::external("settings", None);
        let group = ReplacementScope::All.external_groups(&wheel).remove(0);
        let mut saved = Wheels::default();
        saved.wheels[0].slots[0].label = "设置菜单".into();
        saved.wheels[0].slots[0].action =
            ActionSpec::SendShortcut(crate::shortcut::ShortcutAction::new(vec![0x5b, 0x49]));
        let preview = Preview::for_group(&Catalog::new(&saved, &[]), &group, |_| {});
        assert_eq!(preview.count, Multiplicity::One);
        assert_eq!(
            preview.summary().as_deref(),
            Some("候选 · 发送快捷键 · Win+I")
        );
    }

    #[test]
    fn groups_with_aliases_keep_distinct_cell_choices_and_filter_scroll_positions() {
        let mut wheel = Wheels::default().wheels.remove(0);
        for (slot, label) in wheel.slots.iter_mut().zip(["空白页", "获取网址"]) {
            slot.label = label.into();
            slot.action = super::super::tests::external("same", None);
        }
        let saved = Wheels::default();
        let catalog = Catalog::new(&saved, &[]);
        let group = ReplacementScope::All.external_groups(&wheel).remove(0);
        let preview = |g: &ExternalGroup| Preview::for_group(&catalog, g, |_| {});
        assert!(preview(&group).multiple());
        assert_eq!(preview(&group).kinds, ["Chrome"]);
        for cell in &group.cells {
            let one = group.for_cell(&wheel, *cell).unwrap();
            assert_eq!(preview(&one).count, Multiplicity::One);
        }
        let mut ids = HashSet::new();
        for filter in [ListFilter::All, ListFilter::Matched, ListFilter::Multiple] {
            for all_layouts in [false, true] {
                let panel = ReplacementPanel {
                    filter,
                    all_layouts,
                    ..Default::default()
                };
                assert!(ids.insert(panel.scroll_id()));
            }
        }
    }
}
