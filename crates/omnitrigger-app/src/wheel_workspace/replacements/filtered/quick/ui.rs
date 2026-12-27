use super::*;

// 提示可核对的预设类型，不把同名的已存动作当作等价替代。
fn pending_hint(
    catalog: &Catalog<'_>,
    slot: &WheelSlot,
    process: &str,
    scenes: &CompiledScenes,
) -> &'static str {
    let label = slot.label.trim();
    for kind in [PresetKind::Native, PresetKind::EaClip] {
        let Some(action) = catalog.preset_hint(kind, label, MAX_CHOICES) else {
            continue;
        };
        if chrome_links::needs_chrome_page(&action)
            && (chrome_links::is_other_app(process)
                || slot
                    .scene
                    .as_deref()
                    .is_some_and(|scene| chrome_links::scene_excludes_chrome(scenes, scene)))
        {
            continue;
        }
        return match (kind, chrome_links::uses_connector(&action)) {
            (PresetKind::EaClip, true) => "待选 · EaClip + 连接器",
            (PresetKind::EaClip, false) => "待选 · EaClip",
            (PresetKind::Native, true) => "待选 · 浏览器连接器",
            (PresetKind::Native, false) => "待选 · 内置预设",
        };
    }
    "待选 · 同名候选需核对"
}

impl Workspace {
    fn change_quick_view(&mut self, shown: &Rc<View>, view: View, cx: &mut Context<Self>) {
        if !self.quick_source_current(shown) {
            return;
        }
        if let Some(draft) = self.filtered_mut() {
            let switching = draft.quick.visible != view.visible;
            draft.quick = Rc::new(view);
            self.smooth_scroll.reset(SCROLL);
            if switching {
                self.reset_external_scroll();
            }
            self.error = None;
            cx.notify();
        }
    }

    fn quick_switch(&self, draft: &Draft, cx: &mut Context<Self>) -> Div {
        let shown = draft.quick.clone();
        let label = if shown.visible {
            "查看原轮盘"
        } else {
            "逐格取舍"
        };
        div().flex_none().child(
            small(button("quick-mode", label, Tone::Secondary, true)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change_quick_view(
                        &shown,
                        View {
                            visible: !shown.visible,
                            ..*shown
                        },
                        cx,
                    );
                },
            )),
        )
    }

    pub(crate) fn filtered_quick_entry(&self, cx: &mut Context<Self>) -> Option<Div> {
        let draft = self.wheel_replacements.as_ref()?.filtered.as_ref()?;
        (draft.application().is_some()
            && matches!(draft.step, Step::Select)
            && !draft.quick.visible)
            .then(|| self.quick_switch(draft, cx))
    }

    fn quick_navigation(&self, draft: &Draft, count: usize, cx: &mut Context<Self>) -> Div {
        let page = draft.quick_page(count);
        let pages = count.div_ceil(PER_PAGE);
        let total: usize = draft.rows.iter().map(|r| r.group.count).sum();
        let mut tabs = theme::segments().flex_1();
        for (id, label, pending) in [
            ("quick-all", format!("全部 {total}"), false),
            (
                "quick-pending",
                format!("待选 {}", draft.bulk_counts().0),
                true,
            ),
        ] {
            let shown = draft.quick.clone();
            let active = shown.pending == pending;
            tabs = tabs.child(theme::segment(id, label, active).flex_1().px(px(5.)).when(
                !active,
                |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.change_quick_view(
                            &shown,
                            View {
                                visible: true,
                                pending,
                                page: 0,
                            },
                            cx,
                        );
                    }))
                },
            ));
        }
        let mut bar = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(tabs);
        if pages > 1 {
            for (id, label, next) in [
                ("quick-prev", "上一页", page.checked_sub(1)),
                (
                    "quick-next",
                    "下一页",
                    (page + 1 < pages).then_some(page + 1),
                ),
            ] {
                let shown = draft.quick.clone();
                bar = bar.child(
                    small(button(id, label, Tone::Ghost, next.is_some()))
                        .px(px(3.))
                        .when_some(next, |el, target| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.change_quick_view(
                                    &shown,
                                    View {
                                        page: target,
                                        ..*shown
                                    },
                                    cx,
                                );
                            }))
                        }),
                );
                if id == "quick-prev" {
                    bar = bar.child(caption(format!("{} / {pages}", page + 1)));
                }
            }
        }
        bar
    }

    fn quick_item(
        &self,
        draft: &Draft,
        catalog: &Catalog<'_>,
        position: usize,
        place: Place,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let pick = draft.decision_at(place)?;
        let (Some(process), slot) = place.cell.get(&draft.source)? else {
            return None;
        };
        let matched = catalog.has_choice_for_label(&slot.label);
        let (state, color) = match pick {
            Pick::Keep if !matched => ("待选 · 无替换建议".to_owned(), theme::TEXT_DIM),
            Pick::Keep => (
                pending_hint(catalog, slot, process, &self.wheel_scenes).to_owned(),
                theme::TEXT_MUTED,
            ),
            Pick::ManualKeep => ("手动保留".to_owned(), theme::ACCENT),
            Pick::Omit => ("手动省去".to_owned(), theme::RECORD_TEXT),
            Pick::BulkOmit => ("批量省去".to_owned(), theme::RECORD_TEXT),
            Pick::Replace(choice) | Pick::Preset(_, choice) => {
                let verb = if pick.is_preset() { "预选" } else { "手选" };
                (
                    format!("{verb} · {}", compare::compact(&choice.action)),
                    theme::ACCENT_2,
                )
            }
            Pick::Individual(_) => return None,
        };
        let mut location = slot_position(place.cell.slot, slot);
        if let Some(scene) = &slot.scene {
            location.push_str(&format!(" · 场景 {scene}"));
        }
        let hint = format!(
            "{} · {} · {}\n{}",
            slot.label,
            location,
            draft.rows[place.parent].group.provider(),
            state
        );
        let mut options = theme::segments().flex_none().p(px(2.));
        for (id, label, decision, selected) in [
            (
                "quick-keep",
                "保留",
                Decision::Keep,
                matches!(pick, Pick::ManualKeep),
            ),
            (
                "quick-omit",
                "省去",
                Decision::Omit,
                matches!(pick, Pick::Omit | Pick::BulkOmit),
            ),
            (
                "quick-replace",
                if matched { "替换" } else { "无候选" },
                Decision::Replace,
                pick.replacement().is_some(),
            ),
        ] {
            let enabled = !self.recording
                && self.wheels_error.is_none()
                && (matched || !matches!(decision, Decision::Replace));
            let shown = draft.quick.clone();
            options = options.child(
                theme::segment((id, place.cell.slot), label, selected)
                    .w(px(54.))
                    .px(px(4.))
                    .h(px(26.))
                    .when(!enabled, |el| {
                        el.opacity(0.45).cursor(gpui::CursorStyle::Arrow)
                    })
                    .when(enabled, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_quick(&shown, position, place, decision, cx);
                        }))
                    }),
            );
        }
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .max_w(px(160.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .child(slot.label.clone()),
            )
            .child(caption(location).flex_1().min_w_0().truncate());
        let info = div()
            .id(("quick-info", place.cell.slot))
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(3.))
            .tooltip(theme::text_tooltip(hint.into()))
            .child(title)
            .child(caption(state).text_color(rgb(color)).truncate());
        Some(
            div()
                .h(px(58.))
                .flex_none()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .border_b_1()
                .border_color(rgb(theme::DIVIDER))
                .child(info)
                .child(options),
        )
    }

    pub(in crate::wheel_workspace::replacements::filtered) fn filtered_quick_list(
        &self,
        draft: &Draft,
        catalog: &Catalog<'_>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !draft.quick_active() {
            return None;
        }
        let places = draft.quick_places();
        let first = draft.quick_page(places.len()) * PER_PAGE;
        let mut rows = stack().gap(px(0.));
        for (position, &place) in places.iter().skip(first).take(PER_PAGE).enumerate() {
            if let Some(item) = self.quick_item(draft, catalog, position, place, cx) {
                rows = rows.child(item);
            }
        }
        if places.is_empty() {
            rows = rows.child(caption("没有待选格了。切到“全部”可继续调整。").pt(px(20.)));
        }
        let scroll = div()
            .id(SCROLL)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pr(px(8.))
            .child(rows);
        let heading = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("逐格取舍 · {}", draft.application()?)),
            )
            .child(self.quick_switch(draft, cx));
        let shown = draft.quick.clone();
        let enabled = (draft.app_only || draft.counts().changed() > 0)
            && !self.recording
            && self.wheels_error.is_none();
        let review = button("quick-review", "核对副本", Tone::Primary, enabled)
            .flex_none()
            .when(enabled, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    if this.quick_source_current(&shown) {
                        this.check_filtered_copy(false, cx);
                    }
                }))
            });
        Some(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .pr(px(20.))
                .pt(px(6.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(heading)
                .child(self.quick_navigation(draft, places.len(), cx))
                .child(self.smooth_scroll.wrap(SCROLL, scroll).with_scrollbar())
                .child(review),
        )
    }
}
