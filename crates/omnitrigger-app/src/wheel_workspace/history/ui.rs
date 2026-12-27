//! 在原格的确认页选择是否同时更换其他布局的相同调用。
use super::Change;
use crate::{button, caption, icon, small, theme, Context, Div, Icon, Tone, Workspace};
use gpui::{div, prelude::*, px, FontWeight};
use std::rc::Rc;

const PAGE: usize = 6;

#[derive(Clone, Copy)]
enum Pick {
    Toggle(usize),
    All(bool),
    Page(usize),
}

impl Workspace {
    fn update_history_picks(&mut self, shown: &Rc<Change>, pick: Pick, cx: &mut Context<Self>) {
        if self.recording || self.wheels_error.is_some() || !self.wheel_replacing {
            return;
        }
        let Some(active) = &mut self.wheel_history_change else {
            return;
        };
        if !Rc::ptr_eq(shown, active)
            || matches!(pick, Pick::Page(page) if page >= shown.others.len().div_ceil(PAGE))
        {
            return;
        }
        // 旧页的点击和确认不能用于已经改过勾选的快照。
        let change = Rc::make_mut(active);
        match pick {
            Pick::Toggle(index) => change.toggle(index),
            Pick::All(checked) => change.select_all(checked),
            Pick::Page(page) => change.page = page,
        }
        cx.notify();
    }

    pub(crate) fn history_matches(
        &self,
        change: &Rc<Change>,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let total = change.others.len();
        if total == 0 {
            return None;
        }
        let control = |id: &'static str, text: &str, pick: Option<Pick>| {
            let shown = Rc::clone(change);
            let pick = pick.filter(|_| can_edit);
            small(button(id, text.to_owned(), Tone::Secondary, pick.is_some())).when_some(
                pick,
                |el, pick| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.update_history_picks(&shown, pick, cx)
                    }))
                },
            )
        };
        let all = change.picked.len() == total;
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(caption(format!(
                "同一轮盘的相同调用 · 已选 {}/{total}",
                change.picked.len()
            )))
            .child(control(
                "history-others-all",
                if all {
                    "清空勾选"
                } else {
                    "全选其余格"
                },
                Some(Pick::All(!all)),
            ));
        let mut list = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(header);
        let pages = total.div_ceil(PAGE);
        if pages > 1 {
            let page = change.page;
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(control(
                        "history-others-prev",
                        "上一页",
                        page.checked_sub(1).map(Pick::Page),
                    ))
                    .child(caption(format!("{} / {pages}", page + 1)))
                    .child(control(
                        "history-others-next",
                        "下一页",
                        (page + 1 < pages).then_some(Pick::Page(page + 1)),
                    )),
            );
        }
        for (index, cell) in change
            .others
            .iter()
            .enumerate()
            .skip(change.page * PAGE)
            .take(PAGE)
        {
            let (_, slot) = cell.get(&change.wheel)?;
            let place = cell.description(&change.wheel)?;
            let picked = change.picked.contains(&index);
            let shown = Rc::clone(change);
            let tint = if picked {
                theme::ACCENT_2
            } else {
                theme::BORDER_HI
            };
            let check = div()
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(theme::rgb(tint))
                .when(picked, |el| el.child(icon(Icon::Check, 13., tint)));
            let detail = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(slot.label.clone()),
                )
                .child(caption(place.clone()).truncate());
            list = list.child(
                div()
                    .id(("history-other", index))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(9.))
                    .py(px(5.))
                    .rounded(px(8.))
                    .bg(theme::rgb(if picked {
                        theme::SURFACE_HI
                    } else {
                        theme::SURFACE
                    }))
                    .tooltip(theme::text_tooltip(
                        format!("{} · {place}", slot.label).into(),
                    ))
                    .child(check)
                    .child(detail)
                    .when(can_edit, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(theme::rgb(theme::SURFACE_HI)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_history_picks(&shown, Pick::Toggle(index), cx)
                            }))
                    }),
            );
        }
        Some(list)
    }
}
