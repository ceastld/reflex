//! 单独预览直连组合，临时勾选和保存仍沿用轮盘方案的同一条路径。
use super::*;

impl Workspace {
    fn quick_layouts(
        &self,
        change: &Rc<routes::Change>,
        all: &routes::Picks,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = all.all_selected(&change.rows);
        let mut filter = self.home.route_filter.clone();
        filter.select(change, all, None);
        let checked = filter.picked(change, all).unwrap_or_default();
        let remaining = checked.all_selected(&change.rows);
        let mut counts = BTreeMap::new();
        for row in &rows {
            *counts.entry(row.process.as_deref()).or_insert(0usize) += 1;
        }
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(detail_line("替换范围", theme::TEXT_MUTED).mr(px(4.)));
        let single = counts.len() == 1;
        let options = (!single).then_some((None, rows.len())).into_iter().chain(
            counts
                .into_iter()
                .map(|(process, count)| (Some(process), count)),
        );
        for (index, (layout, count)) in options.enumerate() {
            let name = layout.map_or("全部", routes::layout_name);
            let current = single || layout == self.home.route_filter.layout();
            let chosen = remaining
                .iter()
                .filter(|r| layout.is_none_or(|p| r.process.as_deref() == p))
                .count();
            let draft = change.clone();
            let picks = self.home.route_picks.clone();
            let layout = layout.map(|process| process.map(str::to_owned));
            let hint = format!("「{name}」已勾选 {chosen}/{count} 格。切换范围会保留勾选，确认时只替换当前范围内勾选的格子。");
            let chip = small(button(
                ("quick-scope", index),
                name.to_owned(),
                Tone::Secondary,
                true,
            ))
            // 给计数保留固定空间，防止取消勾选后分组换行，把下一行推到指针下。
            .gap(px(4.))
            .px(px(7.))
            .child(
                div()
                    .flex_none()
                    .w(px(if count > 9 { 38. } else { 22. }))
                    .text_right()
                    .child(format!("{chosen}/{count}")),
            )
            .max_w(px(216.))
            .truncate()
            .when(current, |el| {
                el.bg(theme::rgb(theme::ACCENT_BG))
                    .border_color(theme::rgb(theme::ACCENT_LINE))
                    .text_color(theme::rgb(theme::ACCENT))
            })
            .tooltip(theme::text_tooltip(hint.into()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.quick_route_review(&draft, &picks, layout.as_ref().map(|p| p.as_deref()), cx);
            }));
            bar = bar.child(chip);
        }
        bar
    }

    pub(super) fn quick_review_card(
        &self,
        change: &Rc<routes::Change>,
        selected: &[&routes::Row],
        all: &routes::Picks,
        cx: &mut Context<Self>,
    ) -> Div {
        let trial_rows: Vec<_> = selected
            .iter()
            .copied()
            .filter(|row| matches!(row.route, Route::EaClip(verb) if verb != Verb::CollectCopy))
            .collect();
        let card = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .bg(theme::rgb(theme::ROW))
            .rounded(px(12.));
        let header = |title: &str| {
            div().flex().items_center().gap(px(8.)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{title} · {}", change.before.name)),
            )
        };
        if let Some(ticket) = self.home.wheel_trial.as_ref() {
            let ticket = ticket.clone();
            let count = ticket.plan.count();
            let layouts = trial_rows
                .iter()
                .map(|row| routes::layout_name(row.process.as_deref()))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join("、");
            let cancel = button(
                "quick-cancel-wheel-trial",
                "取消试用",
                Tone::Secondary,
                true,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cancel_wheel_trial(&ticket, cx);
            }));
            return card
                .child(
                    header("试用直连")
                        .child(detail_line("仅限本次 · 尚未保存", theme::ACCENT))
                        .child(cancel),
                )
                .child(detail_line(
                    "切到目标应用，用原组合或右键快拖呼出这个轮盘。快拖松手不会执行，请点击试用格确认。",
                    theme::TEXT,
                ))
                .child(detail_line(
                    "点击会真实执行，操作一次或关闭轮盘后恢复原轮盘。刷新、切换 Reflex 页面或关闭到托盘会取消试用。",
                    theme::TEXT_SOFT,
                ))
                .child(detail_line(
                    format!("试用范围 · EaClip {count} 格 · {layouts}"),
                    theme::ACCENT,
                ))
                .child(quick_summary::other_replacements(&trial_rows))
                .child(detail_line(
                    "未勾选的格子、场景格和「编辑轮盘」等非 EaClip 格不可用。缺少依赖的格子会在轮盘中禁用。",
                    theme::TEXT_MUTED,
                ));
        }
        let picks = self.home.route_picks.clone();
        let Some(scoped) = self.home.route_filter.scoped(change, all) else {
            return detail_line("可选布局已变化，请刷新后重新核对。", theme::DANGER);
        };
        let rows = change.effective_rows(&scoped);
        let visible = scoped.all_selected(&rows);
        let problem = self.check_route_review(change).err();
        let ready = problem.is_none();
        let mut actions = div().flex().flex_wrap().items_center().gap(px(8.));
        let back = if self.quick_from_local_list() {
            "取消核对"
        } else {
            "返回原选择"
        };
        for (id, label, restore) in [
            ("quick-back", back, true),
            ("quick-adjust", "逐格调整", false),
        ] {
            let draft = change.clone();
            let shown = picks.clone();
            actions = actions.child(
                button(
                    id,
                    label,
                    if restore {
                        Tone::Ghost
                    } else {
                        Tone::Secondary
                    },
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.leave_quick_routes(&draft, &shown, restore, cx);
                })),
            );
        }
        if routes::SettingsCleanup::new(change, &picks).is_some() {
            let draft = change.clone();
            let shown = picks.clone();
            actions = actions.child(
                button(
                    "quick-settings-cleanup",
                    "清空设置菜单…",
                    Tone::Secondary,
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_settings_cleanup(&draft, &shown, cx);
                })),
            );
        }
        let draft = change.clone();
        let save = button(
            "quick-confirm",
            if selected.is_empty() {
                "确认替换".into()
            } else {
                format!("确认替换 {} 格", selected.len())
            },
            Tone::Primary,
            ready,
        )
        .when(ready, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.finish_route_review(&draft, &picks, true, cx);
            }))
        });
        card.child(header("核对直连").child(detail_line(
            format!("已选 {}/{} 格 · 尚未保存", selected.len(), visible.len()),
            theme::ACCENT,
        )))
            .child(self.quick_layouts(change, all, cx))
            .when_some(remaining::summary(change, selected), |el, text| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(detail_line(text, theme::TEXT_SOFT))
                        .child(div().flex_1())
                        .child(detail_line("按行勾选 · 悬停查看方位", theme::TEXT_MUTED)),
                )
            })
            .child(self.quick_summary(change, &visible, selected, cx))
            .when(selected.iter().any(|row| row.label == "云笔记"), |el| {
                let text = if selected.iter().any(|row| row.route == Route::EaClip(Verb::NewNote)) {
                    "旧笔记不会迁移。新建会打开空白草稿，核对收藏夹后手动保存。需 EaClip GPUI 0.34.13 或更新版。"
                } else {
                    "云笔记只改入口，不迁移旧笔记。右侧按钮只改本行已勾选的格子，可切换布局分别选择。"
                };
                el.child(detail_line(text, theme::TEXT_SOFT))
            })
            .child(detail_line(
                "只替换当前范围内勾选的格子，快捷键不变。其余格子保留原动作，可稍后继续核对。",
                theme::TEXT_SOFT,
            ))
            .when(self.home.wheel_undo.is_some(), |el| {
                el.child(detail_line(
                    "保存后，之前的轮盘撤销记录将失效。",
                    theme::TEXT_SOFT,
                ))
            })
            .when_some(problem, |el, reason| {
                el.child(detail_line(reason, theme::DANGER))
            })
            .when(!trial_rows.is_empty(), |el| {
                let draft = change.clone();
                let shown = self.home.route_picks.clone();
                let hint = "下一次在目标应用用原组合或右键快拖呼出轮盘。点击一次或关闭轮盘后恢复原轮盘，不保存方案。";
                let trial = button("quick-wheel-trial", "试用直连", Tone::Secondary, true)
                    .tooltip(theme::text_tooltip(hint.into()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.arm_wheel_trial(&draft, &shown, cx);
                    }));
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(trial)
                        .child(
                            detail_line(
                                format!("只试用已勾选的 {} 个 EaClip 格。快拖松手不会执行。呼出后点击确认，未保存也会真实执行。", trial_rows.len()),
                                theme::TEXT_SOFT,
                            )
                            .min_w_0()
                            .flex_1(),
                        ),
                )
            })
            .child(actions.child(div().flex_1()).child(save))
    }
}
