//! 副本筛选页一次只展开一个调用的候选；分页、返回和核对均不写配置。
use super::*;

impl Workspace {
    fn filtered_choices(&mut self, index: usize, cx: &mut Context<Self>) {
        let catalog = Catalog::new(&self.wheels, self.triggers.bindings());
        if let Some(draft) = self
            .wheel_replacements
            .as_mut()
            .and_then(|panel| panel.filtered.as_mut())
        {
            self.error = draft.open_choices(index, &catalog).err();
            cx.notify();
        }
    }

    fn filtered_header(&self, step: &Step, cx: &mut Context<Self>) -> Div {
        let title = match step {
            Step::Select => "筛选另存",
            Step::Candidates { .. } => "选择替换动作",
            Step::Review => "核对副本",
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                small(button("filtered-back", "返回", Tone::Ghost, true)).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(panel) = &mut this.wheel_replacements {
                            if let Some(draft) = &mut panel.filtered {
                                if matches!(draft.step, Step::Select) {
                                    panel.filtered = None;
                                } else {
                                    draft.step = Step::Select;
                                }
                                this.error = None;
                                cx.notify();
                            }
                        }
                    },
                )),
            )
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                small(button("filtered-close", "取消", Tone::Ghost, true)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.wheel_replacements = None;
                        this.error = None;
                        cx.notify();
                    },
                )),
            )
    }

    fn filtered_candidates(&self, row: &Row, choices: &[Candidate], cx: &mut Context<Self>) -> Div {
        let mut panel = stack().child(lines(
            format!("{} · {} 格", row.group.label, row.group.count),
            row.group.layouts.join("、"),
        ));
        if choices.is_empty() {
            return panel.child(caption("暂无候选，请返回保留或省去此项。"));
        }
        let mut setup = None;
        for (i, candidate) in choices.iter().enumerate() {
            let unavailable = self.group_unavailable(&row.group, &candidate.action);
            if setup.is_none()
                && row
                    .group
                    .mismatch(&self.wheel_scenes, &candidate.action)
                    .is_none()
            {
                setup = self.wheel_action_setup(&candidate.action, cx);
            }
            let active = unavailable.is_none() && !self.recording;
            let chosen =
                matches!(&row.pick, Pick::Replace(existing) if existing.as_ref() == candidate);
            let select = small(button(
                ("filtered-use", i),
                if chosen { "已选用" } else { "选用" },
                Tone::Secondary,
                active,
            ))
            .when(active, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(draft) = this.filtered_mut() {
                        draft.choose(i);
                        this.error = None;
                        cx.notify();
                    }
                }))
            });
            panel = panel.child(
                card().flex_none().p(px(10.)).child(
                    stack()
                        .child(candidate_summary(candidate, unavailable.as_deref()))
                        .child(select),
                ),
            );
        }
        panel.when_some(setup, |panel, setup| panel.child(setup))
    }

    fn filtered_row(
        &self,
        index: usize,
        row: &Row,
        catalog: &Catalog<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let group = &row.group;
        let mut matched = false;
        catalog.visit(group, |_| matched = true);
        let mut segments = theme::segments();
        for (id, label, omit) in [
            ("filtered-keep", "保留", false),
            ("filtered-omit", "省去", true),
        ] {
            let chosen = matches!((&row.pick, omit), (Pick::Keep, false) | (Pick::Omit, true));
            segments = segments.child(
                theme::segment((id, index), label, chosen)
                    .flex_1()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) = this.filtered_mut() {
                            draft.set_omitted(Some(index), omit);
                            this.error = None;
                            cx.notify();
                        }
                    })),
            );
        }
        let replacing = matches!(row.pick, Pick::Replace(_));
        let replace = theme::segment(
            ("filtered-replace", index),
            if matched { "替换" } else { "无候选" },
            replacing,
        )
        .flex_1()
        .when(!matched, |el| {
            el.opacity(0.45).cursor(gpui::CursorStyle::Arrow)
        })
        .when(matched, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| this.filtered_choices(index, cx)))
        });
        let mut item = stack()
            .gap(px(5.))
            .child(lines(
                format!("{} · {} 格", group.label, group.count),
                format!("{} · {}", group.provider(), group.layouts.join("、")),
            ))
            .child(segments.child(replace));
        if let Pick::Replace(choice) = &row.pick {
            item = item.child(caption(format!("改为 {}", action_detail(&choice.action))).w_full());
        }
        item
    }

    fn filtered_review_row(&self, draft: &Draft, row: &Row) -> Div {
        let verb = match row.pick {
            Pick::Omit => "省去",
            Pick::Replace(_) => "替换",
            Pick::Keep => "保留",
        };
        let mut item = stack().child(lines(
            format!("{verb} · {} · {} 格", row.group.label, row.group.count),
            row.group.provider(),
        ));
        if let Pick::Replace(choice) = &row.pick {
            let unavailable = self.group_unavailable(&row.group, &choice.action);
            item = item.child(
                card()
                    .p(px(10.))
                    .child(candidate_summary(choice, unavailable.as_deref())),
            );
        }
        if matches!(row.pick, Pick::Keep) {
            return item.child(caption(row.group.layouts.join("、")).w_full());
        }
        for (layout, slots) in layouts(&draft.source) {
            let positions: Vec<_> = slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| {
                    draft.scope.includes(layout, slot) && slot.action == row.group.action
                })
                .map(|(i, slot)| {
                    let scene = slot
                        .scene
                        .as_ref()
                        .map(|name| format!(" · 场景 {name}"))
                        .unwrap_or_default();
                    format!("{} {}{scene}", i + 1, slot.label)
                })
                .collect();
            if !positions.is_empty() {
                item = item.child(
                    caption(format!(
                        "{} · 槽位 {}",
                        layout.unwrap_or("通用"),
                        positions.join("、")
                    ))
                    .w_full(),
                );
            }
        }
        item
    }

    fn filtered_pager(&self, draft: &Draft, position: usize, cx: &mut Context<Self>) -> Div {
        let pages = draft.rows.len().div_ceil(PAGE_SIZE);
        let mut pager = div().flex().items_center().justify_between();
        for (id, label, next, active) in [
            ("filtered-prev", "上一页", false, draft.page > 0),
            ("filtered-next", "下一页", true, draft.page + 1 < pages),
        ] {
            if next {
                pager = pager.child(caption(format!("{} / {pages}", draft.page + 1)));
            }
            pager = pager.child(
                small(button((id, position), label, Tone::Secondary, active)).when(active, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) = this.filtered_mut() {
                            draft.page = if next {
                                (draft.page + 1).min(pages - 1)
                            } else {
                                draft.page.saturating_sub(1)
                            };
                            cx.notify();
                        }
                    }))
                }),
            );
        }
        pager
    }

    pub(in crate::wheel_workspace::replacements) fn filtered_panel(
        &self,
        draft: &Draft,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut panel = stack()
            .gap(px(12.))
            .child(self.filtered_header(&draft.step, cx));
        if let Step::Candidates { index, choices } = &draft.step {
            return panel.child(self.filtered_candidates(&draft.rows[*index], choices, cx));
        }
        let review = matches!(draft.step, Step::Review);
        let counts = draft.counts();
        panel = panel
            .child(caption(draft.scope.description()).w_full())
            .child(lines(
                format!(
                    "保留 {} 格 · 替换 {} 格 · 省去 {} 格",
                    counts.kept, counts.replaced, counts.omitted
                ),
                if counts.outside > 0 {
                    format!(
                        "另有 {} 格不在范围内，副本仍有 {} 格外部调用。",
                        counts.outside,
                        counts.remaining()
                    )
                } else {
                    format!("副本还会保留 {} 格外部调用。", counts.remaining())
                },
            ));
        if review {
            panel = panel
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("将另存为“{}”", draft.name)),
                )
                .child(
                    caption("原轮盘保持不变，副本不绑定呼出组合。省去格子后，数字键顺序可能变化。")
                        .w_full(),
                );
        } else {
            let restore = counts.kept == 0 && counts.omitted > 0;
            let editable = counts.kept + counts.omitted > 0;
            panel = panel
                .child(caption("默认保留。原轮盘和呼出组合不变。").w_full())
                .child(
                    small(button(
                        "filtered-bulk",
                        if restore {
                            "撤销省去"
                        } else {
                            "省去未替换项"
                        },
                        Tone::Secondary,
                        editable,
                    ))
                    .when(editable, |button| {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(draft) = this.filtered_mut() {
                                draft.set_omitted(None, !restore);
                                this.error = None;
                                cx.notify();
                            }
                        }))
                    }),
                );
        }
        let enabled = counts.changed() > 0 && !self.recording && self.wheels_error.is_none();
        if !review && draft.rows.len() > 3 {
            panel = panel.child(
                button("filtered-check", "核对副本", Tone::Primary, enabled).when(enabled, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| this.check_filtered_copy(false, cx)))
                }),
            );
        }
        let catalog = (!review).then(|| Catalog::new(&self.wheels, self.triggers.bindings()));
        let pages = draft.rows.len().div_ceil(PAGE_SIZE);
        if pages > 1 {
            panel = panel.child(self.filtered_pager(draft, 0, cx));
        }
        for (index, row) in draft
            .rows
            .iter()
            .enumerate()
            .skip(draft.page * PAGE_SIZE)
            .take(PAGE_SIZE)
        {
            let item = match &catalog {
                Some(catalog) => self.filtered_row(index, row, catalog, cx),
                None => self.filtered_review_row(draft, row),
            };
            panel = panel.child(card().flex_none().p(px(10.)).child(item));
        }
        if pages > 1 && draft.rows.len() - draft.page * PAGE_SIZE > 3 {
            panel = panel.child(self.filtered_pager(draft, 1, cx));
        }
        if review && draft.page + 1 == pages {
            panel = panel.child(
                button("filtered-save", "确认另存", Tone::Primary, enabled).when(enabled, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| this.check_filtered_copy(true, cx)))
                }),
            );
        } else if !review {
            panel = panel.child(
                button("filtered-check-end", "核对副本", Tone::Primary, enabled).when(
                    enabled,
                    |el| {
                        el.on_click(
                            cx.listener(|this, _, _, cx| this.check_filtered_copy(false, cx)),
                        )
                    },
                ),
            );
        }
        panel
    }
}
