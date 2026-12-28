//! 副本筛选页一次只展开一个调用的候选；分页、返回和核对均不写配置。
use super::*;

const DISCARDED: &str = "已退出筛选，未另存副本。";

fn location(wheel: &WheelDefinition, group: &ExternalGroup) -> String {
    if !group.individual {
        return group.layouts.join("、");
    }
    let cell = group.cells[0];
    let Some((layout, slot)) = cell.get(wheel) else {
        return "原格子已变化，请重新筛选。".into();
    };
    slot_location(layout, cell.slot, slot)
}

impl Workspace {
    fn open_filtered_row(
        &mut self,
        from: PagePosition,
        index: usize,
        by_cell: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = self
            .wheel_replacements
            .as_mut()
            .and_then(|panel| panel.filtered.as_mut())
            .filter(|d| d.page_position() == from && !d.quick_active())
        {
            let catalog =
                Catalog::new(&self.wheels, self.triggers.bindings()).for_filter(draft.search_site);
            self.error = if by_cell {
                draft.open_cells(index, &catalog)
            } else {
                draft.open_choices(index, &catalog)
            }
            .err();
            if self.error.is_none() {
                self.reset_external_scroll();
            }
            cx.notify();
        }
    }

    fn filtered_header(&self, draft: &Draft, cx: &mut Context<Self>) -> Div {
        let step = &draft.step;
        let title = match step {
            Step::Select => "筛选另存",
            Step::Cells(_) => "逐格选择",
            Step::Candidates { .. } => "选择替换动作",
            Step::Review => "核对副本",
            Step::Remaining { .. } => "剩余外部动作",
        };
        let details = matches!(step, Step::Remaining { .. });
        let back = match step {
            Step::Select => "返回列表",
            Step::Remaining { .. } => "返回核对",
            _ => "返回",
        };
        let direct_root = draft.direct && matches!(step, Step::Select);
        let position = draft.page_position();
        let back = small(button("filtered-back", back, Tone::Ghost, true)).on_click(cx.listener(
            move |this, _, _, cx| {
                let Some(panel) = &mut this.wheel_replacements else {
                    return;
                };
                let Some(draft) = panel
                    .filtered
                    .as_mut()
                    .filter(|d| d.page_position() == position)
                else {
                    return;
                };
                if matches!(draft.step, Step::Select) {
                    if draft.direct {
                        return;
                    }
                    panel.filtered = None;
                    this.status = DISCARDED.into();
                } else {
                    draft.back();
                }
                this.error = None;
                cx.notify();
            },
        ));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(!direct_root, |header| header.child(back))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when(!details, |header| {
                header.child(
                    small(button("filtered-close", "取消另存", Tone::Ghost, true)).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.wheel_replacements = None;
                            this.status = DISCARDED.into();
                            this.error = None;
                            cx.notify();
                        }),
                    ),
                )
            })
    }

    fn filtered_application(&self, draft: &Draft, process: &str, cx: &mut Context<Self>) -> Div {
        let mut block = stack().gap(px(6.));
        let select = matches!(draft.step, Step::Select);
        if select {
            let enabled = !self.recording && self.wheels_error.is_none();
            let mut tabs = theme::segments();
            for (id, label, app_only) in [
                ("filtered-full-copy", "完整副本", false),
                ("filtered-app-only", "仅此应用", true),
            ] {
                let active = draft.app_only == app_only;
                tabs = tabs.child(
                    theme::segment(id, label, active)
                        .flex_1()
                        .when(!enabled, |el| {
                            el.opacity(0.5).cursor(gpui::CursorStyle::Arrow)
                        })
                        .when(enabled && !active, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.set_filtered_app_only(app_only, cx);
                            }))
                        }),
                );
            }
            block = block.child(tabs);
        }
        let description = if draft.app_only {
            let mut text = format!(
                "只带入 {process} 布局，含场景格。通用布局使用默认的复制、粘贴、全选和撤销。"
            );
            let other = draft.other_external_count();
            if other > 0 {
                text.push_str(&format!("范围外的 {other} 个外部动作格不带入。"));
            }
            text
        } else {
            format!("完整副本保留所有布局。只筛选 {process} 的外部动作，含场景格。")
        };
        block = block.child(caption(description).w_full());
        let packages = draft.package_count();
        if packages > 0 {
            block = block.child(
                caption(format!(
                    "此应用仍有 {packages} 格调用动作包，请在“动作清单”中核对依赖。"
                ))
                .w_full()
                .text_color(rgb(theme::ACCENT_2)),
            );
        }
        if select {
            block = block.child(caption("原轮盘不变，副本需另设呼出组合。").w_full());
        }
        block
    }

    fn filtered_candidates(
        &self,
        draft: &Draft,
        row: &Row,
        choices: &Rc<[Candidate]>,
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
            let label = if row.pick.replacement() != Some(candidate) {
                "选用"
            } else if row.pick.is_preset() {
                "已预选 · 改为手动选用"
            } else {
                "已选用"
            };
            let select = small(button(("filtered-use", i), label, Tone::Secondary, active)).when(
                active,
                |button| {
                    let shown = choices.clone();
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_filtered_candidate(&shown, i, cx);
                    }))
                },
            );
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
        let from = draft.page_position();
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
            heading =
                heading.child(
                    small(button(
                        ("filtered-cells", index),
                        label,
                        Tone::Secondary,
                        true,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_filtered_row(from, index, true, cx)
                    })),
                );
        }
        let mut item = stack().gap(px(5.)).child(heading);
        if let Pick::Individual(parts) = &row.pick {
            let counts = Counts::from_rows(parts);
            let presets = parts.iter().filter(|part| part.pick.is_preset()).count();
            item = item.child(caption(format!(
                "保留 {} 格 · 替换 {} 格 · 省去 {} 格",
                counts.kept, counts.replaced, counts.omitted
            )));
            if presets > 0 {
                item = item.child(
                    caption(format!("其中预选 {presets} 格，可点“调整各格”核对。"))
                        .text_color(rgb(theme::ACCENT_2)),
                );
            }
            if row.uniform_pick().is_some() {
                item = item.child(
                    small(button(
                        ("filtered-rejoin", index),
                        "转回整组选择",
                        Tone::Ghost,
                        true,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) =
                            this.filtered_mut().filter(|d| d.page_position() == from)
                        {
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
        let keep = if matches!(row.pick, Pick::ManualKeep) {
            "手动保留"
        } else {
            "保留"
        };
        let omit_label = match row.pick {
            Pick::Omit => "手动省去",
            Pick::BulkOmit => "批量省去",
            _ => "省去",
        };
        for (id, label, omit) in [
            ("filtered-keep", keep, false),
            ("filtered-omit", omit_label, true),
        ] {
            let chosen = matches!(
                (&row.pick, omit),
                (Pick::Keep | Pick::ManualKeep, false) | (Pick::Omit | Pick::BulkOmit, true)
            );
            let hint = match (&row.pick, omit) {
                (Pick::ManualKeep, false) | (Pick::Omit, true) => {
                    "已手动选择，再点一次恢复默认保留。"
                }
                (Pick::BulkOmit, true) => "点此改为手动省去，撤销批量时仍会省去。",
                (_, true) => "手动省去，撤销批量时仍会省去。",
                (_, false) => "手动保留，跳过预选和批量省去。",
            };
            segments = segments.child(
                theme::segment((id, index), label, chosen)
                    .flex_1()
                    .tooltip(theme::text_tooltip(hint.into()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) =
                            this.filtered_mut().filter(|d| d.page_position() == from)
                        {
                            draft.set_omitted(Some(index), omit);
                            this.error = None;
                            cx.notify();
                        }
                    })),
            );
        }
        let replacement = row.pick.replacement();
        let replace = theme::segment(
            ("filtered-replace", index),
            if matched { "替换" } else { "无候选" },
            replacement.is_some(),
        )
        .flex_1()
        .when(!matched, |el| {
            el.opacity(0.45).cursor(gpui::CursorStyle::Arrow)
        })
        .when(matched, |el| {
            el.on_click(
                cx.listener(move |this, _, _, cx| this.open_filtered_row(from, index, false, cx)),
            )
        });
        let detail = if group.individual {
            format!("{} · {}", group.label, group.provider())
        } else {
            group.source_hint(&draft.source)
        };
        item = item.child(caption(detail).w_full());
        if replacement.is_none() {
            item = item.when_some(preview.note(), |el, note| el.child(note));
        }
        item = item.child(segments.child(replace));
        if let Some(choice) = replacement {
            let verb = if row.pick.is_preset() {
                "预选"
            } else {
                "改为"
            };
            item = item.child(lines(
                format!("{verb} {}", compare::compact(&choice.action)),
                choice.origin.clone(),
            ));
        }
        item
    }

    fn filtered_review_row(&self, draft: &Draft, row: &Row) -> Div {
        let verb = match row.pick {
            Pick::Omit => "手动省去",
            Pick::BulkOmit => "批量省去",
            Pick::Replace(_) => "替换",
            Pick::Preset(PresetKind::Native, _) => "内置预选",
            Pick::Preset(PresetKind::EaClip, _) => "EaClip 预选",
            Pick::Keep => "保留",
            Pick::ManualKeep => "手动保留",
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
        if let Some(choice) = row.pick.replacement() {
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
                    format!("{} {}{scene}", slot_position(i, slot), slot.label)
                })
                .collect();
            if !positions.is_empty() {
                item = item.child(
                    caption(format!(
                        "{} · {}",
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
        let from = draft.page_position();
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
                        if this
                            .filtered_mut()
                            .is_some_and(|draft| draft.turn_page(from, next))
                        {
                            this.reset_external_scroll();
                            cx.notify();
                        }
                    }))
                }),
            );
        }
        pager
    }

    fn show_remaining(&mut self, area: Area, cx: &mut Context<Self>) {
        if self
            .filtered_mut()
            .is_some_and(|draft| draft.open_remaining(area))
        {
            self.reset_external_scroll();
            cx.notify();
        }
    }

    fn filtered_remaining(&self, draft: &Draft, area: Area, cx: &mut Context<Self>) -> Div {
        let remaining = &draft.remaining;
        let inside = remaining.rows(Area::Inside).len();
        let outside = remaining.rows(Area::Outside).len();
        let mut panel =
            stack().child(caption(format!("本次筛选 · {}", draft.scope.description())).w_full());
        if inside > 0 && outside > 0 {
            let mut tabs = theme::segments();
            for (id, label, target) in [
                (
                    "remaining-inside",
                    format!("范围内 {inside} 格"),
                    Area::Inside,
                ),
                (
                    "remaining-outside",
                    format!("范围外 {outside} 格"),
                    Area::Outside,
                ),
            ] {
                tabs = tabs.child(theme::segment(id, label, target == area).flex_1().when(
                    target != area,
                    |tab| {
                        tab.on_click(cx.listener(move |this, _, _, cx| {
                            this.show_remaining(target, cx);
                        }))
                    },
                ));
            }
            panel = panel.child(tabs);
        } else {
            let summary = if outside > 0 {
                format!("范围内已无外部动作，范围外还有 {outside} 格")
            } else {
                format!("剩余 {inside} 格外部动作，全部在筛选范围内")
            };
            panel = panel.child(div().font_weight(FontWeight::SEMIBOLD).child(summary));
        }
        panel = panel.child(
            caption("按副本方位列出直接外部调用，含已停用的格子。脚本和插件的其他依赖未计入。")
                .w_full(),
        );
        let rows = remaining.rows(area);
        let first = draft.page * PAGE_SIZE;
        let paged = draft.pages() > 1;
        if paged {
            panel = panel.child(self.filtered_pager(draft, 0, cx));
        }
        for row in rows.iter().skip(first).take(PAGE_SIZE) {
            let item = lines(row.label.clone(), row.provider.clone())
                .child(caption(row.location.clone()).w_full());
            panel = panel.child(card().flex_none().p(px(10.)).child(item));
        }
        if paged && rows.len().saturating_sub(first) > 3 {
            panel = panel.child(self.filtered_pager(draft, 1, cx));
        }
        panel.child(
            button("remaining-back", "返回核对", Tone::Secondary, true).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(draft) = this.filtered_mut() {
                        draft.back();
                        cx.notify();
                    }
                },
            )),
        )
    }

    fn filtered_bulk_actions(
        &self,
        draft: &Draft,
        catalog: &Catalog<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = !self.recording && self.wheels_error.is_none();
        let (pending, bulk) = draft.bulk_counts();
        let mut panel = stack().gap(px(6.));
        let from = draft.page_position();
        let mut browser_actions = false;
        let mut collect_page = false;
        let mut needs_eaclip = false;
        let mut waiting = 0;
        for (id, undo_id, kind) in [
            (
                "filtered-presets",
                "filtered-undo-native",
                PresetKind::Native,
            ),
            (
                "filtered-eaclip",
                "filtered-undo-eaclip",
                PresetKind::EaClip,
            ),
        ] {
            let count = draft.preset_count(kind);
            let offers = draft.pending_presets(kind, catalog, &self.wheel_scenes, |action| {
                self.replacement_unavailable(action).is_none()
            });
            if kind == PresetKind::Native {
                panel = panel.when_some(
                    self.filtered_search_sites(draft, offers.search, cx),
                    |el, sites| el.child(sites),
                );
            }
            if kind == PresetKind::EaClip {
                let verbs = draft.eaclip_matches(&self.wheel_scenes);
                if verbs.iter().any(|(_, n)| *n == 0) {
                    panel = panel.child(
                        caption("两种网页收藏只预选允许 Chrome 的专属格，通用格可手选。").w_full(),
                    );
                }
                if verbs.iter().any(|(_, n)| *n > 0) {
                    let labels = verbs
                        .iter()
                        .filter(|(_, n)| *n > 0)
                        .map(|(v, n)| format!("{} {n}", v.wheel_label()))
                        .collect::<Vec<_>>()
                        .join("、");
                    panel = panel.child(caption(format!("EaClip 匹配范围 · {labels}")).w_full());
                }
            }
            if offers.ready + count > 0 {
                let mut row = div().flex().gap(px(6.)).w_full();
                let verb = if count > 0 { "补选" } else { "预选" };
                for (key, action, n, undo) in [
                    (id, verb, offers.ready, false),
                    (undo_id, "撤销", count, true),
                ] {
                    if n == 0 {
                        continue;
                    }
                    let label = match kind {
                        PresetKind::Native => format!("{action}内置 {n} 格"),
                        PresetKind::EaClip => format!("{action} EaClip {n} 格"),
                    };
                    row = row.child(
                        small(button(key, label, Tone::Secondary, enabled))
                            .flex_1()
                            .when(enabled, |button| {
                                button.on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_filtered_presets(kind, undo, from, cx)
                                }))
                            }),
                    );
                }
                panel = panel.child(row);
            }
            if offers.waiting > 0 {
                match kind {
                    PresetKind::Native => browser_actions = offers.connector,
                    PresetKind::EaClip => {
                        needs_eaclip = true;
                        collect_page = offers.connector;
                    }
                }
                waiting += offers.waiting;
                let description = if kind == PresetKind::EaClip {
                    if offers.ready > 0 && offers.connector {
                        format!("收藏网页 · 待准备浏览器连接器 {} 格", offers.waiting)
                    } else {
                        format!("EaClip · 暂不可选 {} 格", offers.waiting)
                    }
                } else {
                    let names = offers.names[..offers.names.len().min(4)].join("、");
                    let more = if offers.names.len() > 4 { "等" } else { "" };
                    let category = if offers.connector {
                        "浏览器连接器"
                    } else {
                        "内置"
                    };
                    format!(
                        "{category} · 暂不可选 {} 格 · {names}{more}",
                        offers.waiting
                    )
                };
                panel = panel.child(
                    caption(description)
                        .w_full()
                        .text_color(rgb(theme::ACCENT_2)),
                );
            }
        }
        if waiting > 0 {
            if self.test_data {
                panel = panel
                    .child(caption("测试档不安装日常扩展，暂不可选的格子仍在待选中。").w_full());
            } else {
                let setup = needs_eaclip.then(|| self.inline_eaclip_setup(cx)).flatten();
                if browser_actions || (collect_page && setup.is_none()) {
                    panel =
                        panel.when_some(self.inline_browser_setup(cx), |el, setup| el.child(setup));
                }
                panel = panel.when_some(setup, |el, setup| el.child(setup));
                panel = panel.child(
                    caption("准备好后再点预选或补选。取消另存不会撤销已安装或启用的扩展。")
                        .w_full(),
                );
            }
            panel = panel.child(caption(format!("批量省去也会移除这 {waiting} 格。")).w_full());
        }
        let mut actions = div().w_full().flex().gap(px(6.));
        for (id, label, n, omit) in [
            ("filtered-bulk", "省去待选", pending, true),
            ("filtered-undo-bulk", "撤销批量", bulk, false),
        ] {
            if n == 0 {
                continue;
            }
            actions = actions.child(
                small(button(
                    id,
                    format!("{label} {n} 格"),
                    Tone::Secondary,
                    enabled,
                ))
                .flex_1()
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) =
                            this.filtered_mut().filter(|d| d.page_position() == from)
                        {
                            draft.set_omitted(None, omit);
                            this.error = None;
                            cx.notify();
                        }
                    }))
                }),
            );
        }
        panel.child(actions)
    }

    // 逐格清单和右侧选项共用候选索引，一次渲染只扫描一遍所有轮盘和绑定。
    pub(crate) fn filtered_wheel_panels(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(Option<Div>, Div)> {
        let draft = self.wheel_replacements.as_ref()?.filtered.as_ref()?;
        let catalog = matches!(draft.step, Step::Select | Step::Cells(_)).then(|| {
            Catalog::new(&self.wheels, self.triggers.bindings()).for_filter(draft.search_site)
        });
        let list = catalog
            .as_ref()
            .and_then(|index| self.filtered_quick_list(draft, index, cx));
        Some((list, self.filtered_panel(draft, catalog.as_ref(), cx)))
    }

    fn filtered_panel(
        &self,
        draft: &Draft,
        catalog: Option<&Catalog<'_>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut panel = stack().gap(px(12.)).child(self.filtered_header(draft, cx));
        if let Step::Remaining { area, .. } = draft.step {
            return panel.child(self.filtered_remaining(draft, area, cx));
        }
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
        let counts = if let Step::Cells(parent) = draft.step {
            let group = &draft.rows[parent].group;
            panel = panel.child(caption(format!("{} · {} 格", group.label, group.count)).w_full());
            Counts::from_rows(draft.selection())
        } else {
            panel = panel.child(match draft.application() {
                Some(process) => self.filtered_application(draft, process, cx),
                None => caption(draft.scope.description()).w_full(),
            });
            draft.counts()
        };
        panel = panel.child(lines(
            format!(
                "外部动作 · 保留 {} 格 · 替换 {} 格 · 省去 {} 格",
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
            } else if counts.remaining() == 0 {
                "副本不含“外部动作”格。程序、脚本和插件仍可能有其他依赖。".into()
            } else {
                format!("副本还会保留 {} 格外部调用。", counts.remaining())
            },
        ));
        if let Some(catalog) = catalog {
            panel = panel
                .child(caption("待选格默认保留。点“保留”或“省去”锁定，再点恢复默认。按格名预选和批量省去只处理各页待选格。").w_full())
                .child(self.filtered_bulk_actions(draft, catalog, cx));
        } else {
            panel = panel.when_some(self.filtered_search_sites(draft, 0, cx), |el, sites| {
                el.child(sites)
            });
            if let Some(area) = draft.remaining.first_area() {
                panel = panel.child(
                    button(
                        "filtered-show-remaining",
                        format!("查看剩余外部动作 {} 格", counts.remaining()),
                        Tone::Secondary,
                        true,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_remaining(area, cx);
                    })),
                );
            }
            panel = panel
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("将另存为“{}”", draft.name)),
                )
                .child(
                    caption("原轮盘不变，副本需另设呼出组合。省去格子后，数字键顺序可能变化。")
                        .w_full(),
                );
        }
        let enabled = (counts.changed() > 0 || draft.app_only)
            && !self.recording
            && self.wheels_error.is_none();
        if draft.quick_active() {
            return panel;
        }
        if matches!(draft.step, Step::Select) && draft.rows.len() > 3 {
            panel = panel.child(
                button("filtered-check", "核对副本", Tone::Primary, enabled).when(enabled, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| this.check_filtered_copy(false, cx)))
                }),
            );
        }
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
            let item = match catalog {
                Some(catalog) => self.filtered_row(draft, index, row, catalog, cx),
                None => self.filtered_review_row(draft, row),
            };
            panel = panel.child(card().flex_none().p(px(10.)).child(item));
        }
        if pages > 1 && draft.row_count() - draft.page * PAGE_SIZE > 3 {
            panel = panel.child(self.filtered_pager(draft, 1, cx));
        }
        if draft.can_save() {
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
