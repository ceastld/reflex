//! 清空是单独的明确选择。未勾选的设置菜单不跟随同批直连替换。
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
                "全不选"
            } else {
                "全选"
            },
            Tone::Secondary,
            true,
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_settings_cleanup(&draft, &current, None, cx);
        }));
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                detail_line(
                    format!("选择要清空的设置菜单 · {chosen}/{total} 格"),
                    theme::TEXT,
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(div().flex_1())
            .child(select_all);
        div().flex().flex_col().gap(px(3.)).child(title).children(
            shown.targets.iter().enumerate().map(|(i, row)| {
                let draft = change.clone();
                let current = shown.clone();
                let checked = shown.selected.contains(&i);
                let name = routes::layout_name(row.process.as_deref()).to_owned();
                div()
                    .id(("cleanup-setting", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(30.))
                    .gap(px(10.))
                    .px(px(5.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::rgb(theme::SURFACE_HI)))
                    .tooltip(theme::text_tooltip(
                        format!("{name} · {}", row.route_position()).into(),
                    ))
                    .child(picker::mark(usize::from(checked), 1))
                    .child(detail_line(name, theme::TEXT).min_w_0().flex_1().truncate())
                    .child(detail_line(row.route_position(), theme::TEXT_SOFT).w(px(158.)))
                    .child(if checked {
                        detail_line("清空", theme::DANGER)
                    } else {
                        detail_line("保留", theme::TEXT_MUTED)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_settings_cleanup(&draft, &current, Some(i), cx);
                    }))
            }),
        )
    }

    pub(super) fn settings_cleanup_card(
        &self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        selected: &[&routes::Row],
        cx: &mut Context<Self>,
    ) -> Div {
        let cleared = shown.selected.len();
        let others: Vec<_> = selected
            .iter()
            .copied()
            .filter(|r| r.route != Route::EditWheel)
            .collect();
        let layouts = others
            .iter()
            .map(|r| r.process.as_deref())
            .collect::<std::collections::BTreeSet<_>>();
        let scope = if layouts.len() == 1 {
            routes::layout_name(layouts.first().copied().flatten()).to_owned()
        } else {
            format!("涉及 {} 个布局", layouts.len())
        };
        let protected = selected
            .len()
            .saturating_sub(shown.targets.len() + shown.others);
        let replaced = if shown.also_replace { shown.others } else { 0 };
        let mut previews: Vec<_> = shown
            .selected
            .iter()
            .filter_map(|&i| shown.targets.get(i))
            .collect();
        if shown.also_replace {
            previews.extend(others.iter().copied());
        }
        let problem = self.check_route_review(change).err();
        let ready = cleared > 0 && problem.is_none();
        let label = match (cleared, replaced) {
            (0, _) => "确认清空".to_owned(),
            (n, 0) => format!("确认清空 {n} 格"),
            (n, m) => format!("确认清空 {n} 格，替换 {m} 格"),
        };
        let current = shown.clone();
        let draft = change.clone();
        let confirm = button("cleanup-save", label, Tone::DangerSolid, ready).when(ready, |el| {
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
        div().flex_none().flex().flex_col().gap(px(12.)).p(px(18.))
            .rounded(px(12.)).bg(theme::rgb(theme::ROW))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().flex_1().min_w_0().truncate().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD)
                    .child(format!("清空设置菜单 · {}", change.before.name)))
                .child(detail_line("尚未保存",theme::ACCENT)))
            .child(detail_line("仅移除勾选的旧入口，对应方位留空。未勾选的设置菜单保留原动作。其余格子的方位不变，数字编号可能前移。",theme::TEXT_SOFT))
            .child(self.settings_cleanup_rows(change,shown,cx))
            .when(protected > 0, |el| el.child(detail_line(
                format!("另有 {protected} 个设置菜单是布局内最后一个普通格，已保留。"),
                theme::TEXT_SOFT,
            )))
            .when(shown.others > 0, |el| {
                let current = shown.clone();
                let draft = change.clone();
                el.child(div().id("cleanup-also-replace").flex().items_center().gap(px(10.)).px(px(5.)).h(px(33.))
                    .border_t_1().border_color(theme::rgb(theme::DIVIDER)).cursor_pointer()
                    .hover(|s|s.bg(theme::rgb(theme::SURFACE_HI)))
                    .child(picker::mark(usize::from(shown.also_replace),1))
                    .child(detail_line(format!("同时替换上页勾选的其他 {} 格",shown.others),theme::TEXT).flex_none())
                    .child(detail_line(scope,theme::ACCENT).min_w_0().truncate())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.include_cleanup_replacements(&draft, &current, cx);
                    })))
                    .when(shown.also_replace, |el|el.child(quick_summary::other_replacements(&others)))
            })
            .when_some(remaining::summary(change,&previews), |el,info|el.child(detail_line(info,theme::TEXT_SOFT)))
            .child(detail_line("确认后本批结束，快捷键不变。清空和替换可一起撤销，仅保留最近一批的撤销记录。",theme::TEXT_SOFT))
            .when_some(problem.filter(|_|cleared > 0), |el,reason|el.child(detail_line(reason,theme::DANGER)))
            .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(back).child(div().flex_1()).child(confirm))
    }
}
