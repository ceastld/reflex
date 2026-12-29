//! 原方案之外的选择单列显示，只在用户打开后出现，始终与原方案合并保存。
use super::{picker::Choice, *};

impl Workspace {
    pub(super) fn extra_header(
        &self,
        change: &Rc<routes::Change>,
        selected: &[&routes::Row],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let summary = remaining::summary(change, selected);
        let picks = self.home.route_picks.clone();
        let label = match &picks.extra {
            Some(extra) if !extra.selected.is_empty() => {
                Some(format!("取消另选的 {} 格并收起", extra.selected.len()))
            }
            Some(_) => Some("收起其他入口".to_owned()),
            None if self.home.route_extra_count > 0 => {
                Some(format!("查看其余 {} 个旧入口", self.home.route_extra_count))
            }
            None => None,
        };
        if summary.is_none() && label.is_none() {
            return None;
        }
        let draft = change.clone();
        Some(div().flex().flex_wrap().items_center().gap(px(8.))
            .when_some(summary, |el, text| el.child(detail_line(text, theme::TEXT_SOFT)))
            .child(div().flex_1())
            .when_some(self.home.route_quick.as_ref(), |el, all| {
                let draft = draft.clone();
                let picks = picks.clone();
                let count = all.all_selected(&change.rows).len();
                el.child(
                    small(button("routes-quick", format!("预选直连 {count} 格"), Tone::Secondary, true))
                        .text_color(theme::rgb(theme::ACCENT))
                        .border_color(theme::rgb(theme::ACCENT_LINE))
                        .tooltip(theme::text_tooltip("预选可原位直连的 Quicker 格，选中收藏用只读文字或文件路径。原方案外的文件菜单和剪贴板需手动勾选。不新增或清空格子，确认后才保存。".into()))
                        .on_click(cx.listener(move |this,_,_,cx| {
                            this.quick_route_review(&draft, &picks, None, cx);
                        }))
                )
            })
            .when_some(label, |el, label| el.child(
                small(button("routes-extras", label, Tone::Secondary, true))
                    .tooltip(theme::text_tooltip("可另选原方案所涉布局的文件菜单、剪贴板、设置、笔记和桌面旧入口。收起时取消补选。".into()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_route_extras(&draft, &picks, cx);
                    }))
            )))
    }

    pub(super) fn extra_groups(
        &self,
        change: &Rc<routes::Change>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let extra = self.home.route_picks.effective_extras()?;
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(detail_line("另选", theme::ACCENT).font_weight(FontWeight::SEMIBOLD));
        for (route, title) in [
            (Route::EaClip(Verb::FileMenu), "文件菜单 → EaClip"),
            (Route::EaClip(Verb::ClipToggle), "剪贴板 → EaClip 历史"),
            (Route::EditWheel, "设置菜单 → 编辑轮盘"),
            (Route::EaClip(Verb::OpenFavorites), "云笔记 → 打开收藏"),
            (Route::EaClip(Verb::SearchFavorites), "云笔记 → 搜索收藏"),
            (Route::EaClip(Verb::NewNote), "云笔记 → 新建笔记"),
        ] {
            let indices: Vec<_> = extra
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| (row.route == route).then_some(i))
                .collect();
            if indices.is_empty() {
                continue;
            }
            let n = indices
                .iter()
                .filter(|i| extra.selected.contains(i))
                .count();
            let label = detail_line(format!("{title} {n}/{}", indices.len()), theme::TEXT);
            bar = bar.child(self.route_choice(change, indices, label, Choice::ExtraGroup, cx));
        }
        if extra.rows.iter().any(|row| row.route.clears()) {
            bar = bar.child(detail_line("清空需逐格勾选", theme::RECORD));
        }
        Some(bar)
    }

    pub(super) fn extra_layout_choices(
        &self,
        change: &Rc<routes::Change>,
        process: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let extra = self.home.route_picks.effective_extras()?;
        let mut entries: Vec<_> = extra
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.process.as_deref() == process)
            .collect();
        if entries.is_empty() {
            return None;
        }
        entries.sort_by_key(|(_, row)| match row.route {
            Route::EaClip(Verb::FileMenu) => 0,
            Route::EaClip(Verb::ClipToggle) => 1,
            Route::EditWheel => 2,
            Route::EaClip(Verb::OpenFavorites | Verb::SearchFavorites | Verb::NewNote) => 3,
            Route::ClearDesktopPage | Route::EaClip(Verb::SaveTypedLink) => 4,
            _ => 5,
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .rounded(px(6.))
                .bg(theme::rgb(theme::SURFACE_HI))
                .children(entries.into_iter().map(|(i, row)| {
                    let cell =
                        self.route_choice(change, vec![i], row.route_cell(), Choice::ExtraCell, cx);
                    let line = div().flex_none().flex().items_center().child(cell);
                    let Some((_, other)) = extra.alternate_page.filter(|(index, _)| *index == i)
                    else {
                        return line;
                    };
                    let draft = change.clone();
                    let picks = self.home.route_picks.clone();
                    let label = if other.clears() {
                        "改为清空"
                    } else {
                        "改为手填网址"
                    };
                    line.child(
                        small(button(("route-page-mode", i), label, Tone::Secondary, true))
                            .tooltip(theme::text_tooltip(
                                "切换会取消这一格的勾选，请核对后重新勾选。".into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_route_page(&draft, &picks, i, cx);
                            })),
                    )
                })),
        )
    }
}
