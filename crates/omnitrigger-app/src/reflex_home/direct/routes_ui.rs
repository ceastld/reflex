//! 轮盘方案只核对改动的格子，不进入快捷键试按流程。
use super::{routes::Route, *};
use crate::{
    wheel_editor::direction_name,
    wheel_workspace::{chrome_links::BOOKMARK_HINT, RING_NAMES},
};
use gpui::FontWeight;
use std::collections::BTreeMap;

impl routes::Change {
    fn layout_rows(&self) -> (usize, Div) {
        let mut layouts: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for row in &self.rows {
            layouts.entry(row.process.as_deref()).or_default().push(row);
        }
        let count = layouts.len();
        let mut list = div().flex().flex_col();
        for (index, (process, mut rows)) in layouts.into_iter().enumerate() {
            let name = match process {
                None => "通用",
                Some("@desktop") => "桌面",
                Some(name) => name,
            };
            let line = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(5.))
                .border_t_1()
                .border_color(theme::rgb(theme::DIVIDER))
                .child(
                    detail_line(name.to_owned(), theme::TEXT)
                        .flex_none()
                        .w(px(124.))
                        .truncate()
                        .id(("route-layout", index))
                        .tooltip(theme::text_tooltip(name.to_owned().into())),
                );
            let mut cells = div().flex_1().min_w_0().flex().flex_wrap().gap(px(6.));
            rows.sort_by_key(|row| match row.route {
                Route::SearchPrefix => 0,
                Route::OpenLinks => 1,
                Route::EaClip(Verb::Bookmarks) => 2,
                Route::EaClip(Verb::FileMenu) => 3,
                Route::EaClip(_) => 4,
            });
            for row in rows {
                let p = row.position;
                let ring = RING_NAMES[usize::from(p.ring)];
                let direction = direction_name(p.sector, (p.sectors, p.half_step));
                let (kind, color) = if row.added {
                    ("新增", theme::ACCENT)
                } else {
                    ("替换", theme::TEXT_SOFT)
                };
                let text = format!(
                    "{kind} {} · {ring}{direction} {}/{}",
                    row.label,
                    p.sector + 1,
                    p.sectors
                );
                cells = cells.child(detail_line(text, color).flex_none().w(px(176.)));
            }
            list = list.child(line.child(cells));
        }
        (count, list)
    }

    fn route_details(&self, added: usize) -> (&'static str, Div) {
        let has = |route| self.rows.iter().any(|row| row.route == route);
        let selection = has(Route::SearchPrefix) || has(Route::OpenLinks);
        let eaclip = self
            .rows
            .iter()
            .any(|row| matches!(row.route, Route::EaClip(_)));
        let target = match (selection, eaclip) {
            (true, true) => "Reflex 内置动作和日常 EaClip",
            (true, false) => "Reflex 内置动作",
            _ => "日常 EaClip",
        };
        let mut hints = div().flex().flex_col().gap(px(4.));
        if selection {
            hints = hints.child(detail_line(
                "Reflex 从原窗口读取选区，不模拟复制。",
                theme::TEXT_SOFT,
            ));
            for route in [Route::SearchPrefix, Route::OpenLinks] {
                let Some(row) = self.rows.iter().find(|row| row.route == route) else {
                    continue;
                };
                if let ActionSpec::Selection(action) = route.action() {
                    hints = hints.child(detail_line(
                        format!("{} · {}", row.label, action.description()),
                        theme::TEXT_SOFT,
                    ));
                }
            }
        }
        if has(Route::EaClip(Verb::Bookmarks)) {
            hints = hints.child(detail_line(
                format!("EaClip · {BOOKMARK_HINT}"),
                theme::TEXT_SOFT,
            ));
        }
        if has(Route::EaClip(Verb::FileMenu)) {
            hints = hints.child(detail_line(
                "文件菜单会将资源管理器或 Windows 原生桌面的选中路径交给 EaClip。在其他应用中打开普通菜单。",
                theme::TEXT_SOFT,
            ));
        }
        if self
            .rows
            .iter()
            .any(|row| !row.added && row.route == Route::EaClip(Verb::ClipToggle))
        {
            hints = hints.child(detail_line(
                "剪贴板改用日常 EaClip 的数据，不沿用旧动作的参数。",
                theme::TEXT_SOFT,
            ));
        }
        if added > 0 {
            hints = hints.child(detail_line(
                "新增动作只填入 Chrome 布局的空位，不移动已有格子。",
                theme::TEXT_SOFT,
            ));
        }
        (target, hints)
    }
}

impl Workspace {
    pub(in crate::reflex_home) fn route_review(
        &self,
        preview: &Preview,
        change: &Rc<routes::Change>,
        cx: &mut Context<Self>,
    ) -> Div {
        let added = change.rows.iter().filter(|row| row.added).count();
        let replaced = change.rows.len() - added;
        let (count, list) = change.layout_rows();
        let (target, hints) = change.route_details(added);
        let label = match (replaced, added) {
            (0, _) => format!("新增 {added} 格"),
            (_, 0) => format!("替换 {replaced} 格"),
            _ => format!("替换 {replaced} 格，新增 {added} 格"),
        };
        let problem = self.check_route_review(change).err();
        let enabled = problem.is_none() && !change.rows.is_empty();
        let draft = change.clone();
        let save = button("routes-save", label, Tone::Primary, enabled).when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.finish_route_review(&draft, true, cx);
            }))
        });
        let draft = change.clone();
        let cancel = button("routes-discard", "放弃方案", Tone::Ghost, true).on_click(
            cx.listener(move |this, _, _, cx| this.finish_route_review(&draft, false, cx)),
        );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(18.))
            .bg(theme::rgb(theme::ROW))
            .rounded(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(preview.title.clone()),
                    )
                    .child(detail_line(target, theme::ACCENT).flex_none()),
            )
            .child(detail_line(
                format!(
                    "轮盘「{}」将更改 {count} 个布局，共 {} 格。呼出方式、快捷键和其他格子不变。",
                    change.before.name,
                    change.rows.len()
                ),
                theme::TEXT_SOFT,
            ))
            .child(list)
            .child(hints)
            .when(self.home.wheel_undo.is_some(), |el| {
                el.child(detail_line(
                    "保存后，之前的轮盘撤销记录将失效。",
                    theme::TEXT_SOFT,
                ))
            })
            .when_some(problem, |el, reason| {
                el.child(detail_line(reason, theme::DANGER))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(cancel)
                    .child(div().flex_1())
                    .child(save),
            )
    }
}
