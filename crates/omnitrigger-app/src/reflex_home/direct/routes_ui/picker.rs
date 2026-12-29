//! 按目标动作批量勾选，也可以单独选择某一应用的某个格子。
use super::*;
use crate::assets::Icon;

fn mark(count: usize, total: usize) -> Div {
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
        group: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let skipped = self.home.route_skipped.clone();
        let count = indices.iter().filter(|i| !skipped.contains(i)).count();
        let draft = change.clone();
        let key = if group { "route-group" } else { "route-cell" };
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
                this.toggle_routes(&draft, &skipped, &indices, cx);
            }))
    }

    pub(super) fn route_groups(&self, change: &Rc<routes::Change>, cx: &mut Context<Self>) -> Div {
        let skipped = self.home.route_skipped.clone();
        let mut groups: Vec<(Route, Vec<usize>)> = Vec::new();
        for (index, row) in change.rows.iter().enumerate() {
            if let Some((_, indices)) = groups.iter_mut().find(|(route, _)| *route == row.route) {
                indices.push(index);
            } else {
                groups.push((row.route, vec![index]));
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
                    Route::EaClip(verb) => verb.wheel_label(),
                    Route::EditWheel => "编辑轮盘",
                    Route::SearchPrefix => "搜索选中",
                    Route::OpenLinks => "打开网址",
                    _ => continue,
                };
                let n = indices.iter().filter(|i| !skipped.contains(i)).count();
                let label = detail_line(format!("{name} {n}/{}", indices.len()), theme::TEXT);
                bar = bar.child(self.route_choice(change, indices, label, true, cx));
            }
        }
        let draft = change.clone();
        let label = if skipped.is_empty() {
            "全不选"
        } else {
            "全选"
        };
        bar.child(div().flex_1()).child(
            small(button("routes-all", label, Tone::Ghost, true)).on_click(cx.listener(
                move |this, _, _, cx| {
                    let all = (0..draft.rows.len()).collect::<Vec<_>>();
                    this.toggle_routes(&draft, &skipped, &all, cx);
                },
            )),
        )
    }
}
