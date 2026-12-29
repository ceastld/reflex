//! 单独预览直连组合，临时勾选和保存仍沿用轮盘方案的同一条路径。
use super::*;

impl Workspace {
    fn quick_layouts(
        &self,
        change: &Rc<routes::Change>,
        all: &routes::Picks,
        selected: &[&routes::Row],
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = all.all_selected(&change.rows);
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
            let current = match layout {
                None => selected.len() == rows.len(),
                Some(process) => {
                    (single || selected.len() < rows.len())
                        && selected.iter().all(|r| r.process.as_deref() == process)
                }
            };
            let draft = change.clone();
            let picks = self.home.route_picks.clone();
            let layout = layout.map(|process| process.map(str::to_owned));
            let hint = if layout.is_some() {
                format!("只选「{name}」的 {count} 格，其他布局保持原样。")
            } else {
                format!("选中原方案涉及的布局中可预选的 {count} 格。")
            };
            let chip = small(button(
                ("quick-scope", index),
                format!("{name}  {count}"),
                Tone::Secondary,
                true,
            ))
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
        let picks = self.home.route_picks.clone();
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
        let draft = change.clone();
        let save = button(
            "quick-confirm",
            format!("确认替换 {} 格", selected.len()),
            Tone::Primary,
            ready,
        )
        .when(ready, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.finish_route_review(&draft, &picks, true, cx);
            }))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .bg(theme::rgb(theme::ROW))
            .rounded(px(12.))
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
                            .child(format!("核对直连 · {}", change.before.name)),
                    )
                    .child(detail_line("尚未保存", theme::ACCENT)),
            )
            .child(self.quick_layouts(change, all, selected, cx))
            .when_some(remaining::summary(change, selected), |el, text| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(detail_line(text, theme::TEXT_SOFT))
                        .child(div().flex_1())
                        .child(detail_line("悬停查看布局和方位", theme::TEXT_MUTED)),
                )
            })
            .child(quick_summary::summary(selected))
            .child(detail_line(
                "只原位替换上列格子，快捷键不变。未选的格子保持原样，可回到「我的操作」继续核对。",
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
            .child(actions.child(div().flex_1()).child(save))
    }
}
