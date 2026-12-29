//! 精简只处理上页勾选的格子。设置菜单可按布局改作编辑，收藏格必须另行勾选才会清空。
use super::*;
use routes::{Change, SettingsCleanup};

impl Workspace {
    fn settings_cleanup_rows(
        &self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        cx: &mut Context<Self>,
    ) -> Div {
        let chosen = shown.selected.len();
        let total = shown.targets.len();
        let draft = change.clone();
        let current = shown.clone();
        let select_all = small(button(
            "cleanup-all-settings",
            if chosen == total {
                "取消清空"
            } else {
                "全部清空"
            },
            Tone::Secondary,
            true,
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_settings_cleanup(&draft, &current, None, cx);
        }));
        let title = section("设置菜单", chosen, total)
            .child(detail_line(
                format!("改为编辑轮盘 {} 格", shown.editing.len()),
                theme::TEXT_SOFT,
            ))
            .child(select_all);
        div().flex().flex_col().gap(px(3.)).child(title).children(
            shown.targets.iter().enumerate().map(|(i, row)| {
                let cleared = shown.selected.contains(&i);
                let edit = shown.editing.contains(&i);
                let name = routes::layout_name(row.process.as_deref()).to_owned();
                let mut line = div()
                    .id(("cleanup-setting", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(29.))
                    .gap(px(6.))
                    .px(px(5.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(theme::rgb(theme::SURFACE_HI)))
                    .tooltip(theme::text_tooltip(
                        format!("{name} · {}", row.route_position()).into(),
                    ))
                    .child(detail_line(name, theme::TEXT).min_w_0().flex_1().truncate())
                    .child(detail_line(row.route_position(), theme::TEXT_SOFT).w(px(150.)));
                for (id, label, active, editing) in [
                    ("keep-setting", "保留", !edit && !cleared, edit),
                    ("edit-setting", "编辑轮盘", edit, true),
                    ("clear-setting", "清空", cleared, false),
                ] {
                    let draft = change.clone();
                    let current = shown.clone();
                    let option = small(button((id, i), label, Tone::Secondary, true))
                        .h(px(24.))
                        .when(active, |b| {
                            b.bg(theme::rgb(theme::ACCENT_BG))
                                .border_color(theme::rgb(theme::ACCENT_LINE))
                                .text_color(theme::rgb(if id == "clear-setting" {
                                    theme::DANGER
                                } else {
                                    theme::ACCENT
                                }))
                                .cursor(gpui::CursorStyle::Arrow)
                        })
                        .when(!active, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                if editing {
                                    this.toggle_cleanup_edit(&draft, &current, i, cx);
                                } else {
                                    this.toggle_settings_cleanup(&draft, &current, Some(i), cx);
                                }
                            }))
                        });
                    line = line.child(option);
                }
                line
            }),
        )
    }

    fn optional_cleanup_rows(
        &self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let indices: Vec<_> = shown
            .optional
            .iter()
            .enumerate()
            .filter_map(|(i, row)| (row.label == label).then_some(i))
            .collect();
        let total = indices.len();
        if total == 0 {
            return None;
        }
        let mut chips = div().flex().flex_wrap().gap(px(5.));
        let mut count = 0;
        for &i in &indices {
            let row = &shown.optional[i];
            let name = routes::layout_name(row.process.as_deref());
            let checked = shown.removed.contains(&i);
            count += usize::from(checked);
            let draft = change.clone();
            let current = shown.clone();
            let hint = format!(
                "{name} · {} · 点击{}清空「{label}」",
                row.route_position(),
                if checked { "取消" } else { "选择" }
            );
            let chip = small(button(
                ("optional-cleanup", i),
                name.to_owned(),
                Tone::Secondary,
                true,
            ))
            .h(px(28.))
            .gap(px(6.))
            .max_w(px(214.))
            .truncate()
            .child(picker::mark(usize::from(checked), 1))
            .when(checked, |b| b.text_color(theme::rgb(theme::DANGER)))
            .tooltip(theme::text_tooltip(hint.into()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_cleanup_optional(&draft, &current, &[i], cx);
            }));
            chips = chips.child(chip);
        }
        let draft = change.clone();
        let current = shown.clone();
        let group = small(button(
            ("all-optional", indices[0]),
            if count == total {
                "取消清空"
            } else {
                "全部清空"
            },
            Tone::Secondary,
            true,
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_cleanup_optional(&draft, &current, &indices, cx);
        }));
        let note = if label == "云笔记" {
            "只移除入口，原笔记不动"
        } else {
            "保留 Chrome 当前页收藏"
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    section(label, count, total)
                        .child(detail_line(note, theme::TEXT_SOFT))
                        .child(group),
                )
                .child(chips),
        )
    }

    pub(super) fn settings_cleanup_card(
        &self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        selected: &[&routes::Row],
        cx: &mut Context<Self>,
    ) -> Div {
        let cleared = shown.cleared_count();
        let others: Vec<_> = selected
            .iter()
            .copied()
            .filter(|row| row.route != Route::EditWheel && !shown.clears(row))
            .collect();
        let protected = selected
            .len()
            .saturating_sub(shown.targets.len() + shown.others);
        let previews: Vec<_> = selected
            .iter()
            .copied()
            .filter(|row| shown.includes(row))
            .collect();
        let replaced = previews.len().saturating_sub(cleared);
        let problem = self.check_route_review(change).err();
        let has_choice = cleared > 0 || !shown.editing.is_empty();
        let ready = has_choice && problem.is_none();
        let label = match (cleared, replaced) {
            (0, 0) => "确认精简".to_owned(),
            (0, m) => format!("确认替换 {m} 格"),
            (n, 0) => format!("确认清空 {n} 格"),
            (n, m) => format!("确认清空 {n} 格，替换 {m} 格"),
        };
        let current = shown.clone();
        let draft = change.clone();
        let tone = if cleared > 0 {
            Tone::DangerSolid
        } else {
            Tone::Primary
        };
        let confirm = button("cleanup-save", label, tone, ready).when(ready, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.finish_settings_cleanup(&draft, &current, true, cx);
            }))
        });
        let current = shown.clone();
        let draft = change.clone();
        let back = button("cleanup-cancel", "返回原选择", Tone::Secondary, true).on_click(
            cx.listener(move |this, _, _, cx| {
                this.finish_settings_cleanup(&draft, &current, false, cx);
            }),
        );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(18.))
            .rounded(px(12.))
            .bg(theme::rgb(theme::ROW))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("精简旧入口 · {}", change.before.name)),
                    )
                    .child(detail_line("尚未保存", theme::ACCENT)),
            )
            .child(detail_line(
                "仅处理上页已选格。清空后方位留空，其他格子不挪动，数字编号可能前移。",
                theme::TEXT_SOFT,
            ))
            .when(!shown.targets.is_empty(), |el| {
                el.child(self.settings_cleanup_rows(change, shown, cx))
            })
            .when(protected > 0, |el| {
                el.child(detail_line(
                    format!("另有 {protected} 个设置菜单是布局内最后一个普通格，已保留。"),
                    theme::TEXT_SOFT,
                ))
            })
            .when_some(
                self.optional_cleanup_rows(change, shown, "云笔记", cx),
                |el, section| el.child(section),
            )
            .when_some(
                self.optional_cleanup_rows(change, shown, "网页收藏", cx),
                |el, section| el.child(section),
            )
            .when(!others.is_empty(), |el| {
                let current = shown.clone();
                let draft = change.clone();
                el.child(
                    div()
                        .id("cleanup-also-replace")
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(5.))
                        .h(px(33.))
                        .border_t_1()
                        .border_color(theme::rgb(theme::DIVIDER))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::rgb(theme::SURFACE_HI)))
                        .child(picker::mark(usize::from(shown.also_replace), 1))
                        .child(
                            detail_line(format!("同时替换剩余 {} 格", others.len()), theme::TEXT)
                                .flex_none(),
                        )
                        .child(
                            detail_line("按上页勾选的用途直连，不含设置菜单", theme::TEXT_SOFT)
                                .min_w_0()
                                .truncate(),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.include_cleanup_replacements(&draft, &current, cx);
                        })),
                )
                .when(shown.also_replace, |el| {
                    el.child(quick_summary::other_replacements(&others))
                })
            })
            .when_some(remaining::summary(change, &previews), |el, info| {
                el.child(detail_line(info, theme::TEXT_SOFT))
            })
            .child(detail_line(
                "确认后本批结束，快捷键不变。清空和替换可一起撤销，仅保留最近一批的撤销记录。",
                theme::TEXT_SOFT,
            ))
            .when_some(
                problem.filter(|_| has_choice || shown.also_replace),
                |el, reason| el.child(detail_line(reason, theme::DANGER)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(back)
                    .child(div().flex_1())
                    .child(confirm),
            )
    }
}

fn section(label: &str, count: usize, total: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(detail_line(label.to_owned(), theme::TEXT).font_weight(FontWeight::SEMIBOLD))
        .child(detail_line(
            format!("清空 {count}/{total} 格"),
            if count == 0 {
                theme::TEXT_MUTED
            } else {
                theme::DANGER
            },
        ))
        .child(div().flex_1())
}
