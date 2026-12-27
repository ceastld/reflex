//! 副本筛选页一次只展开一个调用的候选；分页、返回和核对均不写配置。
use super::*;

fn location(wheel: &WheelDefinition, group: &ExternalGroup) -> String {
    if !group.individual {
        return group.layouts.join("、");
    }
    let cell = group.cells[0];
    let Some((layout, slot)) = cell.get(wheel) else {
        return "原格子已变化，请重新筛选。".into();
    };
    let layout = match layout {
        Some("@desktop") => "桌面",
        Some(app) => app,
        None => "通用",
    };
    let position = slot.position.map_or_else(
        || format!("槽位 {}", cell.slot + 1),
        |pos| {
            format!(
                "{} {}/{}",
                crate::wheel_workspace::RING_NAMES[usize::from(pos.ring)],
                pos.sector + 1,
                pos.sectors
            )
        },
    );
    let scene = slot
        .scene
        .as_ref()
        .map(|name| format!(" · 场景 {name}"))
        .unwrap_or_default();
    format!("{layout} · {position}{scene}")
}

impl Workspace {
    fn open_filtered_row(&mut self, index: usize, by_cell: bool, cx: &mut Context<Self>) {
        let catalog = Catalog::new(&self.wheels, self.triggers.bindings());
        if let Some(draft) = self
            .wheel_replacements
            .as_mut()
            .and_then(|panel| panel.filtered.as_mut())
        {
            self.error = if by_cell {
                draft.open_cells(index, &catalog)
            } else {
                draft.open_choices(index, &catalog)
            }
            .err();
            cx.notify();
        }
    }

    fn filtered_header(&self, step: &Step, cx: &mut Context<Self>) -> Div {
        let title = match step {
            Step::Select => "筛选另存",
            Step::Cells(_) => "逐格选择",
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
                                    draft.back();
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

    fn filtered_candidates(
        &self,
        draft: &Draft,
        row: &Row,
        choices: &[Candidate],
        cx: &mut Context<Self>,
    ) -> Div {
        let mut panel = stack().child(lines(
            format!("{} · {} 格", row.group.label, row.group.count),
            location(&draft.source, &row.group),
        ));
        if choices.is_empty() {
            return panel.child(caption("暂无候选，请返回保留或省去此项。"));
        }
        panel = panel.when_some(overview::comparison(choices), |el, note| el.child(note));
        if row.group.count > 1
            && choices.iter().any(|choice| {
                row.group
                    .mismatch(&self.wheel_scenes, &choice.action)
                    .is_some()
            })
        {
            panel = panel.child(
                caption("整组无法使用的网页动作，可返回点“逐格选择”，只替换适用的格子。").w_full(),
            );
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
        draft: &Draft,
        index: usize,
        row: &Row,
        catalog: &Catalog<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let group = &row.group;
        let title = if group.individual {
            location(&draft.source, group)
        } else {
            format!("{} · {} 格", group.label, group.count)
        };
        let adjusted = matches!(row.pick, Pick::Individual(_));
        let mut heading = div().flex().items_center().gap(px(6.)).child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        );
        if group.count > 1 {
            let label = if adjusted {
                "调整各格"
            } else {
                "逐格选择"
            };
            heading = heading.child(
                small(button(
                    ("filtered-cells", index),
                    label,
                    Tone::Secondary,
                    true,
                ))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.open_filtered_row(index, true, cx)),
                ),
            );
        }
        let mut item = stack().gap(px(5.)).child(heading);
        if let Pick::Individual(parts) = &row.pick {
            let counts = Counts::from_rows(parts);
            item = item.child(caption(format!(
                "保留 {} 格 · 替换 {} 格 · 省去 {} 格",
                counts.kept, counts.replaced, counts.omitted
            )));
            if row.uniform_pick().is_some() {
                item = item.child(
                    small(button(
                        ("filtered-rejoin", index),
                        "转回整组选择",
                        Tone::Ghost,
                        true,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) = this.filtered_mut() {
                            draft.rejoin(index);
                            cx.notify();
                        }
                    })),
                );
            }
            return item;
        }
        let preview = Preview::for_group(catalog, group, |_| {});
        let matched = preview.count != Multiplicity::None;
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
            el.on_click(cx.listener(move |this, _, _, cx| this.open_filtered_row(index, false, cx)))
        });
        let detail = if group.individual {
            format!("{} · {}", group.label, group.provider())
        } else {
            group.source_hint()
        };
        item = item.child(caption(detail).w_full());
        if !replacing {
            item = item.when_some(preview.note(), |el, note| el.child(note));
        }
        item = item.child(segments.child(replace));
        if let Pick::Replace(choice) = &row.pick {
            item = item.child(lines(
                format!("改为 {}", compare::compact(&choice.action)),
                choice.origin.clone(),
            ));
        }
        item
    }

    fn filtered_review_row(&self, draft: &Draft, row: &Row) -> Div {
        let verb = match row.pick {
            Pick::Omit => "省去",
            Pick::Replace(_) => "替换",
            Pick::Keep => "保留",
            Pick::Individual(_) => unreachable!("核对页按原格子展开"),
        };
        let heading = if row.group.individual {
            lines(
                format!("{verb} · {}", location(&draft.source, &row.group)),
                format!("{} · {}", row.group.label, row.group.provider()),
            )
        } else {
            lines(
                format!("{verb} · {} · {} 格", row.group.label, row.group.count),
                row.group.provider(),
            )
        };
        let mut item = stack().child(heading);
        if let Pick::Replace(choice) = &row.pick {
            let unavailable = self.group_unavailable(&row.group, &choice.action);
            item = item.child(
                card()
                    .p(px(10.))
                    .child(candidate_summary(choice, unavailable.as_deref())),
            );
        }
        if row.group.individual {
            return item;
        }
        if matches!(row.pick, Pick::Keep) {
            return item.child(caption(location(&draft.source, &row.group)).w_full());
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
        let pages = draft.pages();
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
        if let Step::Candidates { index, choices, .. } = &draft.step {
            return panel.child(self.filtered_candidates(
                draft,
                &draft.selection()[*index],
                choices,
                cx,
            ));
        }
        let review = matches!(draft.step, Step::Review);
        let individual = matches!(draft.step, Step::Cells(_));
        let (scope, counts) = match draft.step {
            Step::Cells(parent) => {
                let group = &draft.rows[parent].group;
                (
                    format!("{} · {} 格", group.label, group.count),
                    Counts::from_rows(draft.selection()),
                )
            }
            _ => (draft.scope.description(), draft.counts()),
        };
        panel = panel.child(caption(scope).w_full()).child(lines(
            format!(
                "保留 {} 格 · 替换 {} 格 · 省去 {} 格",
                counts.kept, counts.replaced, counts.omitted
            ),
            if individual {
                "仅调整这一组。返回后保留各格选择。".into()
            } else if counts.outside > 0 {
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
                .when(!individual, |panel| {
                    panel.child(caption("默认保留。原轮盘和呼出组合不变。").w_full())
                })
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
        if matches!(draft.step, Step::Select) && draft.rows.len() > 3 {
            panel = panel.child(
                button("filtered-check", "核对副本", Tone::Primary, enabled).when(enabled, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| this.check_filtered_copy(false, cx)))
                }),
            );
        }
        let catalog = (!review).then(|| Catalog::new(&self.wheels, self.triggers.bindings()));
        let pages = draft.pages();
        if pages > 1 {
            panel = panel.child(self.filtered_pager(draft, 0, cx));
        }
        let page_rows = draft.selection().iter().flat_map(|row| {
            if review {
                row.decisions()
            } else {
                std::slice::from_ref(row)
            }
        });
        for (index, row) in page_rows
            .enumerate()
            .skip(draft.page * PAGE_SIZE)
            .take(PAGE_SIZE)
        {
            let item = match &catalog {
                Some(catalog) => self.filtered_row(draft, index, row, catalog, cx),
                None => self.filtered_review_row(draft, row),
            };
            panel = panel.child(card().flex_none().p(px(10.)).child(item));
        }
        if pages > 1 && draft.row_count() - draft.page * PAGE_SIZE > 3 {
            panel = panel.child(self.filtered_pager(draft, 1, cx));
        }
        if review && draft.page + 1 == pages {
            panel = panel.child(
                button("filtered-save", "确认另存", Tone::Primary, enabled).when(enabled, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| this.check_filtered_copy(true, cx)))
                }),
            );
        } else if individual {
            panel = panel.child(
                button("filtered-cells-done", "返回筛选", Tone::Primary, true).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(draft) = this.filtered_mut() {
                            draft.back();
                            cx.notify();
                        }
                    }),
                ),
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
