//! 当前布局内逐项选择，一次核对并保存。草稿独立于活动轮盘，关闭即丢弃。
use super::*;

// 页面同时展开的候选卡片不超过一份布局允许的槽位总数。
const MAX_CARDS: usize = 192;

struct Row {
    group: ExternalGroup,
    choices: Vec<Candidate>,
    oversized: bool,
    selected: Option<usize>,
}

impl Row {
    fn choice(&self) -> Option<&Candidate> {
        self.choices.get(self.selected?)
    }
}

pub(super) struct Batch {
    wheel: WheelDefinition,
    scope: ReplacementScope,
    rows: Vec<Row>,
    confirming: bool,
}

impl Batch {
    fn new(wheel: &WheelDefinition, editor: Option<&WheelScope>, catalog: &Catalog<'_>) -> Self {
        let scope = ReplacementScope::Current(editor.cloned());
        let mut remaining = MAX_CARDS;
        let rows = scope
            .external_groups(wheel)
            .into_iter()
            .map(|group| {
                let choices = catalog.choices_up_to(&group, remaining);
                let oversized = choices.is_none();
                let choices = choices.unwrap_or_default();
                remaining -= choices.len();
                Row {
                    choices,
                    oversized,
                    group,
                    selected: None,
                }
            })
            .collect();
        Self {
            wheel: wheel.clone(),
            scope,
            rows,
            confirming: false,
        }
    }

    pub(super) fn scroll_id(&self) -> &'static str {
        if self.confirming {
            "external-batch-confirm"
        } else {
            "external-batch-select"
        }
    }

    fn toggle(&mut self, index: usize, choice: usize) {
        if let Some(row) = self.rows.get_mut(index) {
            if !self.confirming && choice < row.choices.len() {
                row.selected = (row.selected != Some(choice)).then_some(choice);
            }
        }
    }

    fn counts(&self) -> (usize, usize) {
        self.rows
            .iter()
            .filter(|row| row.choice().is_some())
            .fold((0, 0), |(n, slots), row| (n + 1, slots + row.group.count))
    }

    fn apply(
        &self,
        wheels: &mut Wheels,
        index: usize,
        scope: &ReplacementScope,
        bindings: &[Binding],
        scenes: &CompiledScenes,
        unavailable: impl Fn(&ExternalGroup, &ActionSpec) -> Option<String>,
    ) -> Result<usize, String> {
        if !self.confirming || self.counts().0 == 0 {
            return Err("请先勾选并核对替换动作。".into());
        }
        if scope != &self.scope
            || wheels.wheels.get(index) != Some(&self.wheel)
            || !scope
                .external_groups(&self.wheel)
                .iter()
                .eq(self.rows.iter().map(|row| &row.group))
        {
            return Err("轮盘或范围已改变，本批未保存。请重新选择。".into());
        }
        // 所有候选都只在原始配置中查找，避免先改的一项变成后续项的候选。
        let catalog = Catalog::new(wheels, bindings).with_scenes(scenes);
        let mut changes = Vec::new();
        for row in &self.rows {
            let Some(choice) = row.choice() else {
                continue;
            };
            if !catalog
                .choices_up_to(&row.group, MAX_CARDS)
                .is_some_and(|current| current.contains(choice))
            {
                return Err(format!("“{}”的候选已改变，本批未保存。", row.group.label));
            }
            if let Some(reason) = unavailable(&row.group, &choice.action) {
                return Err(format!("“{}”不可用，本批未保存。{reason}", row.group.label));
            }
            changes.push((&row.group.action, &choice.action));
        }
        self.scope.replace_many(&mut wheels.wheels[index], &changes)
    }
}

impl Workspace {
    pub(super) fn start_external_batch(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.wheels_error.is_some() || self.wheel_cell.is_some() {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &mut self.wheel_replacements else {
            return;
        };
        if panel.all_layouts || panel.batch.is_some() || panel.review.is_some() {
            return;
        }
        panel.batch = Some(Batch::new(
            &self.wheels.wheels[index],
            self.wheel_scope.as_ref(),
            &Catalog::new(&self.wheels, self.triggers.bindings()).with_scenes(&self.wheel_scenes),
        ));
        cx.notify();
    }

    fn confirm_external_batch(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.wheels_error.is_some() || self.wheel_cell.is_some() {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &self.wheel_replacements else {
            return;
        };
        let Some(batch) = &panel.batch else {
            return;
        };
        let scope = panel.scope(self.wheel_scope.as_ref());
        let mut proposed = self.wheels.clone();
        match batch.apply(
            &mut proposed,
            index,
            &scope,
            self.triggers.bindings(),
            &self.wheel_scenes,
            |group, action| self.group_unavailable(group, action),
        ) {
            Ok(count) => {
                let from_binding = batch
                    .rows
                    .iter()
                    .filter_map(Row::choice)
                    .any(|choice| choice.from_binding);
                if self.commit_replacements(proposed, from_binding, cx) {
                    self.wheel_replacements = Some(ReplacementPanel::default());
                    self.status = format!("已替换当前布局的 {count} 格，保留名称、位置和场景。");
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn batch_mut(&mut self) -> Option<&mut Batch> {
        self.wheel_replacements.as_mut()?.batch.as_mut()
    }

    fn review_batch_button(
        &self,
        id: &'static str,
        batch: &Batch,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (n, slots) = batch.counts();
        button(
            id,
            format!("核对已选 {n} 项 · {slots} 格"),
            Tone::Primary,
            n > 0,
        )
        .when(n > 0, |b| {
            b.on_click(cx.listener(|this, _, _, cx| {
                if let Some(batch) = this.batch_mut() {
                    batch.confirming = true;
                    cx.notify();
                }
            }))
        })
    }

    pub(super) fn external_batch(&self, batch: &Batch, cx: &mut Context<Self>) -> Div {
        let confirming = batch.confirming;
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                small(button("batch-back", "返回", Tone::Ghost, true)).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(panel) = &mut this.wheel_replacements {
                            if confirming {
                                if let Some(batch) = &mut panel.batch {
                                    batch.confirming = false;
                                }
                            } else {
                                panel.batch = None;
                            }
                            cx.notify();
                        }
                    },
                )),
            )
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if confirming {
                        "核对替换"
                    } else {
                        "批量替换"
                    }),
            )
            .child(
                small(button("batch-close", "取消", Tone::Ghost, true)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.wheel_replacements = None;
                        cx.notify();
                    },
                )),
            );
        let mut panel = stack()
            .gap(px(12.))
            .child(header)
            .child(caption(batch.scope.description()).w_full());
        if confirming {
            panel = panel.child(caption("只更改下列格子。确认后一次保存，不执行动作。"));
        } else {
            panel = panel
                .child(caption("每项最多选一个候选。未勾选的动作保持原样。"))
                .child(self.review_batch_button("batch-next", batch, cx));
        }
        let editable = !self.recording && self.wheels_error.is_none();
        let mut can_save = editable;
        let mut id = 0u64;
        for (index, row) in batch.rows.iter().enumerate() {
            if confirming && row.selected.is_none() {
                continue;
            }
            let group = &row.group;
            let mut item = stack().gap(px(6.)).child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} · {} 格", group.label, group.count)),
            );
            if !confirming {
                item = item
                    .child(caption(group.source_hint(&batch.wheel)).w_full())
                    .when_some(overview::comparison(&row.choices), |el, note| {
                        el.child(note)
                    });
            }
            if confirming {
                for (layout, slots) in layouts(&batch.wheel) {
                    for (i, slot) in slots.iter().enumerate().filter(|(_, slot)| {
                        group.scope.includes(layout, slot) && slot.action == group.action
                    }) {
                        let scene = slot
                            .scene
                            .as_ref()
                            .map(|s| format!(" · 场景 {s}"))
                            .unwrap_or_default();
                        item = item.child(
                            caption(format!(
                                "{} · {}{scene}",
                                slot_position(i, slot),
                                slot.label
                            ))
                            .w_full(),
                        );
                    }
                }
            }
            if row.oversized {
                item = item.child(caption("本页候选太多，这项请返回列表单独核对。"));
            } else if row.choices.is_empty() {
                item = item.child(caption("暂无候选，保留原动作。"));
            }
            let focus = compare::focus(&row.choices);
            for (choice_index, choice) in row.choices.iter().enumerate() {
                let selected = row.selected == Some(choice_index);
                if confirming && !selected {
                    continue;
                }
                let unavailable = self.group_unavailable(group, &choice.action);
                if selected && unavailable.is_some() {
                    can_save = false;
                }
                let mut tile = card()
                    .p(px(10.))
                    .flex_none()
                    .when(selected, |el| el.border_color(rgb(theme::ACCENT)));
                if confirming {
                    tile = tile.child(candidate_summary(choice, unavailable.as_deref()));
                } else {
                    let enabled = editable && (selected || unavailable.is_none());
                    let label = if selected {
                        "已选 · 取消"
                    } else if unavailable.is_some() {
                        "不可选"
                    } else {
                        "选用"
                    };
                    let tone = if selected {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    };
                    let select = small(button(("batch-select", id), label, tone, enabled)).when(
                        enabled,
                        |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(batch) = this.batch_mut() {
                                    batch.toggle(index, choice_index);
                                    cx.notify();
                                }
                            }))
                        },
                    );
                    let title = action_detail(&choice.action);
                    let mut content = stack()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(div().flex_1().min_w_0().text_size(px(13.)).child(title))
                                .child(select),
                        )
                        .child(caption(choice.origin.clone()).w_full());
                    if matches!(choice.action, ActionSpec::Local(_)) {
                        content = content
                            .child(caption(compare::compact_at(&choice.action, focus)).w_full());
                    }
                    if let Some(verb) = eaclip_choice(&choice.action) {
                        content = content.child(caption(eaclip_summary(verb)).w_full());
                    }
                    if let Some(reason) = unavailable {
                        content = content
                            .child(caption(reason).w_full().text_color(rgb(theme::DANGER_TEXT)));
                    }
                    tile = tile.child(content);
                    id += 1;
                }
                item = item.child(tile);
            }
            panel = panel.child(item);
        }
        if confirming {
            let (n, slots) = batch.counts();
            can_save &= n > 0;
            panel.child(
                button(
                    "batch-apply",
                    format!("确认替换 {n} 项 · {slots} 格"),
                    Tone::Primary,
                    can_save,
                )
                .when(can_save, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| this.confirm_external_batch(cx)))
                }),
            )
        } else {
            panel.child(self.review_batch_button("batch-next-end", batch, cx))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::external;
    use super::*;
    use crate::wheels::WheelPosition;

    fn fixture() -> (Wheels, Vec<Binding>, Batch) {
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        wheel.slots = [
            "搜索选中",
            "网页收藏",
            "选中收藏",
            "空白页",
            "获取网址",
            "超链接md",
            "超链接两行",
            "设置菜单",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, name)| WheelSlot {
            action: external(name, None),
            label: name.into(),
            scene: None,
            position: Some(WheelPosition {
                ring: 0,
                sector: i as u8,
                sectors: 8,
                half_step: false,
            }),
        })
        .collect();
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        wheel.copy_layout_to_application(None, "code.exe").unwrap();
        let mut binding = crate::settings::defaults().remove(0);
        binding.message = "空白页".into();
        binding.action = ActionSpec::ShowSearch;
        let bindings = vec![binding];
        let scope = WheelScope::App("chrome.exe".into());
        let batch = Batch::new(
            &wheels.wheels[0],
            Some(&scope),
            &Catalog::new(&wheels, &bindings),
        );
        (wheels, bindings, batch)
    }

    #[test]
    fn pdf_shortcut_is_only_offered_for_a_whole_matching_group() {
        let (mut wheels, _, _) = fixture();
        let wheel = &mut wheels.wheels[0];
        let pdf = &mut wheel.app_overrides[0];
        pdf.process = PDF_EDITOR.into();
        pdf.slots[0].label = "书签".into();
        pdf.slots[1].label = "书签菜单".into();
        pdf.slots[1].action = pdf.slots[0].action.clone();
        let scope = WheelScope::App(PDF_EDITOR.into());
        let mut batch = Batch::new(&wheels.wheels[0], Some(&scope), &Catalog::new(&wheels, &[]));
        let row = &mut batch.rows[0];
        assert_eq!(row.group.count, 2);
        let shortcut = preset_action(&PDF_BOOKMARK.1);
        assert!(!row.choices.iter().any(|c| c.action == shortcut));
        // 即使传入的是合法的单格选择，批量操作也不能把它扩大到整个调用。
        row.group = row
            .group
            .for_cell(&batch.wheel, row.group.cells[0])
            .unwrap();
        row.choices = Catalog::new(&wheels, &[]).choices(&row.group);
        assert_eq!(row.choices[0].action, shortcut);
        batch.toggle(0, 0);
        batch.confirming = true;
        let before = wheels.clone();
        let scenes = CompiledScenes::default();
        assert!(batch
            .apply(&mut wheels, 0, &batch.scope, &[], &scenes, |_, _| None)
            .is_err());
        assert_eq!(wheels, before);

        wheels.wheels[0].app_overrides[0].slots[1].label = "书签".into();
        let mut batch = Batch::new(&wheels.wheels[0], Some(&scope), &Catalog::new(&wheels, &[]));
        batch.toggle(0, 0);
        batch.confirming = true;
        let mut expected = wheels.clone();
        for slot in &mut expected.wheels[0].app_overrides[0].slots[..2] {
            slot.action = shortcut.clone();
        }
        assert_eq!(
            batch.apply(&mut wheels, 0, &batch.scope, &[], &scenes, |_, _| None),
            Ok(2)
        );
        assert_eq!(wheels, expected);
    }

    #[test]
    fn explicit_choices_rewrite_only_the_seven_reviewed_chrome_slots() {
        let (mut wheels, bindings, mut batch) = fixture();
        let mut expected = wheels.clone();
        assert_eq!(batch.counts(), (0, 0));
        assert_eq!(batch.rows.len(), 8);
        assert!(batch.rows[7].choices.is_empty());
        for i in 0..8 {
            batch.toggle(i, 0);
        }
        // 同名触发器优先列出。明确选第二项，才能改成内置空白页。
        let blank = &batch.rows[3];
        assert_eq!(blank.choices.len(), 2);
        assert_eq!(blank.choice().unwrap().action, ActionSpec::ShowSearch);
        batch.toggle(3, 1);
        assert_eq!(
            batch.rows[3].choice().unwrap().action,
            chrome_links::BLANK.action()
        );
        assert_eq!(batch.counts(), (7, 7));
        batch.toggle(2, 0);
        assert_eq!(batch.counts(), (6, 6));
        batch.toggle(2, 0);
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            )
            .is_err());
        assert_eq!(wheels, expected);
        batch.confirming = true;
        batch.toggle(0, 0);
        for i in 0..7 {
            expected.wheels[0].app_overrides[0].slots[i].action =
                batch.rows[i].choice().unwrap().action.clone();
        }
        assert_eq!(
            batch.apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            ),
            Ok(7)
        );
        assert_eq!(wheels, expected);
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            )
            .is_err());
        assert_eq!(wheels, expected);
    }

    #[test]
    fn last_dependency_missing_stale_source_scope_or_candidate_never_partially_applies() {
        let (mut wheels, bindings, mut batch) = fixture();
        let before = wheels.clone();
        batch.confirming = true;
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            )
            .is_err());
        batch.confirming = false;
        for i in [0, 1, 3, 6] {
            batch.toggle(i, 0);
        }
        batch.confirming = true;
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, a| { chrome_links::is_link(a).then(|| "连接器已停用".into()) }
            )
            .is_err());
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &[],
                &CompiledScenes::default(),
                |_, _| None
            )
            .is_err());
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &ReplacementScope::All,
                &bindings,
                &CompiledScenes::default(),
                |_, _| { None }
            )
            .is_err());
        assert_eq!(wheels, before);
        wheels.wheels[0].app_overrides[0].slots.swap(1, 2);
        let changed = wheels.clone();
        assert!(batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            )
            .is_err());
        assert_eq!(wheels, changed);
    }

    #[test]
    fn aliases_choose_exactly_one_target_and_keep_hidden_scene_slots_in_the_count() {
        let (mut wheels, bindings, _) = fixture();
        let slots = &mut wheels.wheels[0].app_overrides[0].slots;
        let mut extra = slots[0].clone();
        extra.scene = Some("writing".into());
        extra.label = "打开网页".into();
        slots.push(extra);
        let mut batch = Batch::new(
            &wheels.wheels[0],
            Some(&WheelScope::App("chrome.exe".into())),
            &Catalog::new(&wheels, &bindings),
        );
        assert_eq!(batch.rows[0].choices.len(), 2);
        batch.toggle(0, 0);
        batch.toggle(0, 1);
        assert_eq!(batch.counts(), (1, 2));
        let choice = batch.rows[0].choices[1].action.clone();
        batch.confirming = true;
        assert_eq!(
            batch.apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            ),
            Ok(2)
        );
        let slots = &wheels.wheels[0].app_overrides[0].slots;
        assert_eq!(slots[0].action, choice);
        assert_eq!(slots[8].action, choice);
        assert_eq!(slots[8].scene.as_deref(), Some("writing"));
    }

    #[test]
    fn a_later_page_action_cannot_partially_rewrite_another_application() {
        let (mut wheels, bindings, _) = fixture();
        let before = wheels.clone();
        let mut batch = Batch::new(
            &wheels.wheels[0],
            Some(&WheelScope::App("code.exe".into())),
            &Catalog::new(&wheels, &bindings),
        );
        batch.toggle(0, 0);
        batch.toggle(4, 0);
        assert_eq!(batch.counts(), (2, 2));
        batch.confirming = true;
        assert_eq!(
            batch.apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                |_, _| None
            ),
            Err(chrome_links::PAGE_ONLY.into())
        );
        assert_eq!(wheels, before);
    }

    #[test]
    fn hidden_scene_is_rechecked_before_single_and_batch_confirmation() {
        let (mut wheels, bindings, _) = fixture();
        let slots = &mut wheels.wheels[0].app_overrides[0].slots;
        let mut hidden = slots[1].clone();
        hidden.scene = Some("writing".into());
        slots.push(hidden);
        let before = wheels.clone();
        let mut batch = Batch::new(
            &wheels.wheels[0],
            Some(&WheelScope::App("chrome.exe".into())),
            &Catalog::new(&wheels, &bindings),
        );
        batch.toggle(0, 0);
        batch.toggle(1, 0);
        assert_eq!(batch.counts(), (2, 3));
        let row = &batch.rows[1];
        let review = Review {
            wheel: batch.wheel.clone(),
            group: row.group.clone(),
            choice: row.choice().cloned(),
        };
        let compile = |process| {
            let definitions = serde_json::from_value(serde_json::json!({
                "writing": {"process_scope":{"deny":[process]}}
            }))
            .unwrap();
            crate::scenes::compile(&definitions, &crate::app_sets::AppSets::new()).unwrap()
        };
        let allowed = compile("code");
        let excluded = compile("chrome");
        let catalog = Catalog::new(&wheels, &bindings);
        assert!(Offer::for_group(&catalog, &row.group, &allowed, |_| true).available);
        let offer = Offer::for_group(&catalog, &row.group, &excluded, |_| true);
        assert_eq!(offer.hint(false), "仅限 Chrome 布局");
        let blocked = |group: &ExternalGroup, action: &ActionSpec| {
            group.mismatch(&excluded, action).map(str::to_owned)
        };
        assert_eq!(
            review.apply(
                &mut wheels,
                0,
                &bindings,
                &CompiledScenes::default(),
                |action| blocked(&review.group, action)
            ),
            Err(chrome_links::PAGE_ONLY.into())
        );
        batch.confirming = true;
        let error = batch
            .apply(
                &mut wheels,
                0,
                &batch.scope,
                &bindings,
                &CompiledScenes::default(),
                blocked,
            )
            .unwrap_err();
        assert!(error.contains(chrome_links::PAGE_ONLY));
        assert_eq!(wheels, before);
    }

    #[test]
    fn list_does_not_count_blocked_plugins_or_links_as_selectable() {
        let (_, _, batch) = fixture();
        let mut offer = Offer::default();
        assert!(!offer.matched);
        offer.include(&batch.rows[1].choices[0].action, false);
        assert!(offer.eaclip && offer.connector && !offer.available);
        assert_eq!(offer.hint(true), "EaClip · 测试档不可选");
        assert_eq!(offer.hint(false), "需 EaClip 和连接器");
        offer.include(&batch.rows[6].choices[0].action, false);
        assert_eq!(offer.hint(false), "需浏览器连接器");
        offer.include(&batch.rows[2].choices[0].action, false);
        assert_eq!(offer.hint(false), "暂不可选");
        offer.include(&batch.rows[0].choices[0].action, true);
        assert!(offer.available);
        let mut offer = Offer::default();
        offer.include(&batch.rows[6].choices[0].action, false);
        assert!(!offer.available && offer.connector && !offer.eaclip);
    }
}
