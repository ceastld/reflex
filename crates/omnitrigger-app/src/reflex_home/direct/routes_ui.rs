//! 轮盘方案只核对改动的格子，不进入快捷键试按流程。
use super::*;
use crate::{wheel_editor::direction_name, wheel_workspace::RING_NAMES};
use gpui::FontWeight;
use std::collections::BTreeMap;

impl Workspace {
    pub(in crate::reflex_home) fn route_review(
        &self,
        preview: &Preview,
        change: &Rc<routes::Change>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut layouts: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for row in &change.rows {
            layouts.entry(row.process.as_deref()).or_default().push(row);
        }
        let mut list = div().flex().flex_col();
        for (index, (process, mut rows)) in layouts.into_iter().enumerate() {
            let name = match process {
                None => "通用",
                Some("@desktop") => "桌面",
                Some(name) => name,
            };
            let mut line = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .py(px(6.))
                .border_t_1()
                .border_color(theme::rgb(theme::DIVIDER))
                .child(
                    detail_line(name.to_owned(), theme::TEXT)
                        .flex_1()
                        .min_w(px(100.))
                        .truncate()
                        .id(("route-layout", index))
                        .tooltip(theme::text_tooltip(name.to_owned().into())),
                );
            rows.sort_by_key(|row| row.verb == Verb::ClipToggle);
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
                line = line.child(detail_line(text, color).flex_none().w(px(180.)));
            }
            list = list.child(line);
        }

        let added = change.rows.iter().filter(|row| row.added).count();
        let replaced = change.rows.len() - added;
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
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(preview.title.clone()),
            )
            .child(detail_line(
                format!(
                    "轮盘「{}」中的下列格子将直连日常 EaClip。呼出方式、快捷键和其他格子不变。",
                    change.before.name
                ),
                theme::TEXT_SOFT,
            ))
            .child(list)
            .when(change.rows.iter().any(|row| row.verb == Verb::FileMenu), |el| {
                el.child(detail_line(
                    "文件菜单会将资源管理器或 Windows 原生桌面的选中路径交给 EaClip。在其他应用中打开普通菜单。",
                    theme::TEXT_SOFT,
                ))
            })
            .when(
                change.rows.iter().any(|row| !row.added && row.verb == Verb::ClipToggle),
                |el| {
                    el.child(detail_line(
                        "剪贴板改用日常 EaClip 的数据，不沿用旧动作的参数。",
                        theme::TEXT_SOFT,
                    ))
                },
            )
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
