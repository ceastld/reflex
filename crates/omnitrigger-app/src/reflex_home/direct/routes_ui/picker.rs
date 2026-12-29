//! 按目标动作批量勾选，也可以单独选择某一应用的某个格子。
use super::*;
use crate::assets::Icon;

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Cell,
    Group,
    ExtraCell,
    ExtraGroup,
}

pub(super) fn mark(count: usize, total: usize) -> Div {
    let color = if count == 0 {
        theme::TEXT_DIM
    } else {
        theme::ACCENT
    };
    div()
        .flex_none()
        .size(px(15.))
        .rounded(px(4.))
        .border_1()
        .border_color(theme::rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .when(count == total, |el| {
            el.bg(theme::rgb(color))
                .child(theme::icon(Icon::Check, 13., theme::ON_ACCENT))
        })
        .when(count > 0 && count < total, |el| {
            el.child(div().w(px(7.)).h(px(2.)).bg(theme::rgb(color)))
        })
}

impl Workspace {
    pub(super) fn route_choice(
        &self,
        change: &Rc<routes::Change>,
        indices: Vec<usize>,
        content: Div,
        choice: Choice,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let picks = self.home.route_picks.clone();
        let extra = matches!(choice, Choice::ExtraCell | Choice::ExtraGroup);
        let count = indices
            .iter()
            .filter(|i| {
                if extra {
                    picks.extra.as_ref().is_some_and(|x| x.selected.contains(i))
                } else {
                    !picks.skipped.contains(i)
                }
            })
            .count();
        let draft = change.clone();
        let key = match choice {
            Choice::Cell => "route-cell",
            Choice::Group => "route-group",
            Choice::ExtraCell
                if picks
                    .extra
                    .as_ref()
                    .and_then(|e| e.rows.get(indices[0]))
                    .is_some_and(|row| row.route == Route::ClearDesktopPage) =>
            {
                "route-extra-clear-page"
            }
            Choice::ExtraCell => "route-extra-cell",
            Choice::ExtraGroup => "route-extra-group",
        };
        div()
            .id((key, indices[0]))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(4.))
            .py(px(3.))
            .rounded(px(5.))
            .cursor_pointer()
            .hover(|el| el.bg(theme::rgb(theme::SURFACE_HI)))
            .child(mark(count, indices.len()))
            .child(content.when(count == 0, |el| el.opacity(0.65)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if extra {
                    this.toggle_route_extras(&draft, &picks, &indices, cx);
                } else {
                    this.toggle_routes(&draft, &picks, &indices, cx);
                }
            }))
    }

    /// 方式按钮是勾选区的同级元素，切换时不改变这一格是否保存。
    pub(super) fn layout_choice(
        &self,
        change: &Rc<routes::Change>,
        i: usize,
        row: &routes::Row,
        cx: &mut Context<Self>,
    ) -> Div {
        let cell = self.route_choice(change, vec![i], row.route_cell(), Choice::Cell, cx);
        let line = div().flex_none().flex().items_center().child(cell);
        let Some(alternative) = change.alternative(i) else {
            return line;
        };
        if self.home.route_picks.skipped.contains(&i) {
            // 留出与四字按钮相同的宽度，旁边的网页收藏不会移到原按钮下方。
            return line.child(div().flex_none().w(px(58.)));
        }
        let picks = self.home.route_picks.clone();
        let draft = change.clone();
        let (mode, label, hint) = if picks.alternatives.contains_key(&i) {
            (
                Verb::CollectCopy,
                "恢复复制",
                "恢复复制选区收藏。使用时会发送 Ctrl+C 并覆盖剪贴板。",
            )
        } else if alternative == Verb::SaveSelectedFiles {
            (
                alternative,
                "改存路径",
                "收藏本机文件和文件夹路径。先在 Reflex 核对，不改写剪贴板。",
            )
        } else {
            (
                alternative,
                "改为只读",
                "只读选中文字。不能读取时取消，不发送 Ctrl+C。",
            )
        };
        line.child(
            detail_line(label, theme::ACCENT)
                .id(("route-text", i))
                .flex_none()
                .px(px(5.))
                .py(px(3.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::rgb(theme::ACCENT_BG)))
                .tooltip(theme::text_tooltip(hint.into()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_route_mode(&draft, &picks, &[i], mode, cx)
                })),
        )
    }

    pub(super) fn route_groups(
        &self,
        change: &Rc<routes::Change>,
        rows: &[routes::Row],
        cx: &mut Context<Self>,
    ) -> Div {
        let picks = self.home.route_picks.clone();
        let mut groups: Vec<(Route, Vec<usize>)> = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            // 复制和只读沿用「选中收藏」组。笔记按实际用途分组。
            let target = if picks.alternatives.contains_key(&index) {
                change.rows[index].route
            } else {
                row.route
            };
            if let Some((_, indices)) = groups.iter_mut().find(|(route, _)| *route == target) {
                indices.push(index);
            } else {
                groups.push((target, vec![index]));
            }
        }
        let mut bar = div().flex().flex_wrap().items_center().gap(px(8.));
        if groups.len() > 1 && groups.iter().any(|(_, indices)| indices.len() > 1) {
            bar = bar.child(detail_line("按动作", theme::TEXT_MUTED));
            for (route, indices) in groups {
                if indices.len() < 2 {
                    continue;
                }
                let name = match route {
                    Route::EaClip(Verb::CollectCopy) => "选中收藏",
                    Route::EaClip(verb) => verb.wheel_label(),
                    Route::EditWheel => "编辑轮盘",
                    Route::SearchPrefix => "搜索选中",
                    Route::OpenLinks => "打开网址",
                    _ => continue,
                };
                let n = indices
                    .iter()
                    .filter(|i| !picks.skipped.contains(i))
                    .count();
                let label = detail_line(format!("{name} {n}/{}", indices.len()), theme::TEXT);
                bar = bar.child(self.route_choice(change, indices, label, Choice::Group, cx));
            }
        }
        let eligible: Vec<_> = (0..change.rows.len())
            .filter(|&i| !picks.skipped.contains(&i) && change.allows_text(i))
            .collect();
        if eligible.len() > 1 {
            let text = eligible.iter().any(|i| !picks.alternatives.contains_key(i));
            let count = eligible
                .iter()
                .filter(|i| picks.alternatives.contains_key(i) != text)
                .count();
            let label = if text {
                format!("{count} 格改为只读")
            } else {
                format!("{count} 格恢复复制")
            };
            let draft = change.clone();
            let snapshot = picks.clone();
            bar = bar.child(
                small(button("routes-text", label, Tone::Secondary, true))
                    .tooltip(theme::text_tooltip(
                        "仅更改已勾选且支持只读文字的「选中收藏」格。桌面和资源管理器不变。".into(),
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mode = if text {
                            Verb::CollectSelection
                        } else {
                            Verb::CollectCopy
                        };
                        this.set_route_mode(&draft, &snapshot, &eligible, mode, cx)
                    })),
            );
        }
        let draft = change.clone();
        let label = match (picks.extra.is_some(), picks.skipped.is_empty()) {
            (true, true) => "原方案全不选",
            (true, false) => "原方案全选",
            (false, true) => "全不选",
            (false, false) => "全选",
        };
        bar.child(div().flex_1()).child(
            small(button("routes-all", label, Tone::Ghost, true)).on_click(cx.listener(
                move |this, _, _, cx| {
                    let all = (0..draft.rows.len()).collect::<Vec<_>>();
                    this.toggle_routes(&draft, &picks, &all, cx);
                },
            )),
        )
    }
}
