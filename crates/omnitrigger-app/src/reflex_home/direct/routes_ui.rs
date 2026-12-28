//! 轮盘方案只核对改动的格子，不进入快捷键试按流程。
use super::{
    routes::{ChromeRoute, Route},
    *,
};
use crate::{
    wheel_editor::direction_name,
    wheel_workspace::{chrome_links, RING_NAMES},
};
use gpui::FontWeight;
use std::collections::BTreeMap;

fn confirmation((replaced, added, cleared): (usize, usize, usize)) -> (String, Tone) {
    let label = [("替换", replaced), ("新增", added), ("清空", cleared)]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(kind, count)| format!("{kind} {count} 格"))
        .collect::<Vec<_>>()
        .join("，");
    let tone = if cleared > 0 {
        Tone::DangerSolid
    } else {
        Tone::Primary
    };
    (label, tone)
}

impl routes::Row {
    fn route_cell(&self) -> Div {
        let p = self.position;
        let ring = RING_NAMES[usize::from(p.ring)];
        let direction = direction_name(p.sector, (p.sectors, p.half_step));
        let position = format!("{ring}{direction} {}/{}", p.sector + 1, p.sectors);
        if self.route.clears() {
            let reason = if self.route == Route::ClearDesktopPage {
                "桌面没有当前网页可收藏。"
            } else {
                "原入口已停用。"
            };
            return div()
                .flex_none()
                .w(px(252.))
                .flex()
                .flex_col()
                .child(
                    detail_line(
                        format!("清空「{}」 · {position}", self.label),
                        theme::DANGER,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .child(detail_line(reason, theme::TEXT_SOFT));
        }
        if let Some(label) = self.route.replacement_label() {
            let width = if self.route == Route::EaClip(Verb::ReopenList) {
                198.
            } else {
                252.
            };
            return detail_line(
                format!("{} → {label} · {position}", self.label),
                theme::TEXT,
            )
            .flex_none()
            .w(px(width));
        }
        let (kind, color) = if self.added {
            ("新增", theme::ACCENT)
        } else {
            ("替换", theme::TEXT_SOFT)
        };
        let name = format!("{kind} {}", self.label);
        let Route::Chrome(route) = self.route else {
            return detail_line(format!("{name} · {position}"), color)
                .flex_none()
                .w(px(176.));
        };
        // 旧格名可能是别名，单列实际动作。四列占用的宽度与其他布局的三列相当。
        let action = match route {
            ChromeRoute::OpenBlank => "新建空白标签页",
            ChromeRoute::CopyUrl => "复制完整网址",
            ChromeRoute::CopyMarkdown => "复制 Markdown 链接",
            ChromeRoute::CopyTitleUrl => "分两行复制标题和网址",
        };
        div()
            .flex_none()
            .w(px(130.))
            .flex()
            .flex_col()
            .child(detail_line(name, color))
            .child(detail_line(action, theme::TEXT))
            .child(detail_line(position, theme::TEXT_MUTED))
    }
}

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
                Some(name) if name.eq_ignore_ascii_case("@desktop") => "桌面",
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
            rows.sort_by_key(|row| match row.route {
                Route::SearchPrefix => 0,
                Route::OpenLinks => 1,
                Route::EaClip(Verb::Bookmarks) => 2,
                Route::EaClip(Verb::FileMenu) => 3,
                Route::EaClip(Verb::CollectCopy) => 5,
                Route::EaClip(Verb::SavePageLink | Verb::SaveSelectedLink) => 6,
                Route::EditWheel => 7,
                Route::EaClip(Verb::NewNote | Verb::SearchFavorites | Verb::OpenFavorites) => 8,
                Route::EaClip(_) => 4,
                Route::ClearDesktopPage => 9,
                Route::ClearDisabledHide => 10,
                Route::Chrome(_) => 11,
            });
            let split = rows.partition_point(|row| !matches!(row.route, Route::Chrome(_)));
            let mut cells = div().flex_1().min_w_0().flex().flex_col().gap(px(6.));
            for group in [&rows[..split], &rows[split..]] {
                if !group.is_empty() {
                    cells = cells.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .children(group.iter().map(|row| row.route_cell())),
                    );
                }
            }
            list = list.child(line.child(cells));
        }
        (count, list)
    }

    fn route_details(&self, added: usize) -> (&'static str, Div) {
        let has = |route| self.rows.iter().any(|row| row.route == route);
        let edit = has(Route::EditWheel);
        let selection = has(Route::SearchPrefix) || has(Route::OpenLinks);
        let blank = has(Route::Chrome(ChromeRoute::OpenBlank));
        let copy_page = self.rows.iter().any(|row| {
            matches!(
                row.route,
                Route::Chrome(
                    ChromeRoute::CopyUrl | ChromeRoute::CopyMarkdown | ChromeRoute::CopyTitleUrl
                )
            )
        });
        let eaclip = self
            .rows
            .iter()
            .any(|row| matches!(row.route, Route::EaClip(_)));
        let target = match (edit || selection || blank || copy_page, eaclip) {
            (true, true) => "Reflex 内置动作和日常 EaClip",
            (true, false) => "Reflex 内置动作",
            (false, true) => "日常 EaClip",
            (false, false) => "清空桌面旧入口",
        };
        let mut hints = div().flex().flex_col().gap(px(4.));
        if edit {
            hints = hints.child(detail_line(
                "「编辑轮盘」只打开该格所在布局的编辑页，不再显示旧设置列表。",
                theme::TEXT_SOFT,
            ));
        }
        let notes = [
            (Verb::NewNote, "新建空白笔记后需手动保存。"),
            (Verb::SearchFavorites, "搜索收藏默认查找本机收藏。"),
            (
                Verb::OpenFavorites,
                "打开收藏会进入收藏页并请求聚焦搜索框。",
            ),
        ]
        .into_iter()
        .filter_map(|(verb, hint)| has(Route::EaClip(verb)).then_some(hint))
        .collect::<String>();
        if !notes.is_empty() {
            hints = hints
                .child(detail_line(
                    "「云笔记」入口改用本机 EaClip，不读取、迁移或同步原笔记。",
                    theme::RECORD,
                ))
                .child(detail_line(notes, theme::TEXT_SOFT));
        }
        if has(Route::EaClip(Verb::CollectCopy)) {
            hints = hints.child(
                detail_line(
                    format!(
                        "选中收藏 → 复制选区收藏 · {}",
                        chrome_links::COLLECT_COPY_HINT
                    ),
                    theme::RECORD,
                )
                .font_weight(FontWeight::SEMIBOLD),
            );
        }
        if has(Route::EaClip(Verb::SaveSelectedLink)) {
            hints = hints.child(detail_line(
                format!(
                    "通用和非 Chrome 应用的「网页收藏」改为收藏选中网址，不读取后台网页。{}",
                    chrome_links::eaclip_hint(Verb::SaveSelectedLink).unwrap_or_default()
                ),
                theme::RECORD,
            ));
        }
        if has(Route::EaClip(Verb::SavePageLink)) {
            hints = hints.child(detail_line(
                format!("Chrome 收藏网页链接 · {}", chrome_links::SAVE_LINK_HINT),
                theme::TEXT_SOFT,
            ));
        }
        if blank || copy_page {
            hints = hints.child(detail_line(
                "Chrome 专用动作需要浏览器连接器和 Chrome 扩展，请在 Chrome 普通窗口触发。",
                theme::TEXT_SOFT,
            ));
        }
        if blank {
            hints = hints.child(detail_line(
                "新建并切换到空白标签页，保留当前标签页。",
                theme::TEXT_SOFT,
            ));
        }
        if copy_page {
            hints = hints.child(detail_line(
                "复制时请只连接一个 Chrome 配置。复制会覆盖剪贴板，完整网址保留查询参数和页内锚点。",
                theme::TEXT_SOFT,
            ));
        }
        if has(Route::Chrome(ChromeRoute::CopyMarkdown)) {
            hints = hints.child(detail_line(
                "Markdown 链接保留网页标题并转义特殊字符，不沿用旧标题过滤规则。",
                theme::TEXT_SOFT,
            ));
        }
        if has(Route::EaClip(Verb::Reopen)) {
            hints = hints.child(detail_line(
                "桌面「重开」按 EaClip 偏好重开或显示列表。点击式轮盘按住左 Ctrl 选中可显示列表，快拖时不要中途按键。",
                theme::TEXT_SOFT,
            ));
        }
        if has(Route::EaClip(Verb::ReopenList)) {
            hints = hints.child(detail_line(
                "桌面「重开列表」只显示最近关闭的文件夹列表。",
                theme::TEXT_SOFT,
            ));
        }
        if selection {
            hints = hints.child(detail_line(
                "选区搜索和打开网址从原窗口读取选区，不模拟复制。",
                theme::TEXT_SOFT,
            ));
            for route in [Route::SearchPrefix, Route::OpenLinks] {
                let Some(row) = self.rows.iter().find(|row| row.route == route) else {
                    continue;
                };
                if let Some(ActionSpec::Selection(action)) = route.action() {
                    hints = hints.child(detail_line(
                        format!("{} · {}", row.label, action.description()),
                        theme::TEXT_SOFT,
                    ));
                }
            }
        }
        if has(Route::EaClip(Verb::Bookmarks)) {
            hints = hints.child(detail_line(
                format!("EaClip · {}", chrome_links::BOOKMARK_HINT),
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
        let counts @ (_, added, cleared) = change.counts();
        let (count, list) = change.layout_rows();
        let (target, hints) = change.route_details(added);
        let (label, tone) = confirmation(counts);
        let problem = self.check_route_review(change).err();
        let enabled = problem.is_none() && !change.rows.is_empty();
        let draft = change.clone();
        let save = button("routes-save", label, tone, enabled).when(enabled, |el| {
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
            .when(cleared > 0, |el| {
                el.child(
                    detail_line(
                        format!("清空后，桌面轮盘的这 {cleared} 个方位将留空。只移除旧入口，不卸载软件或删除数据。"),
                        theme::DANGER,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
            })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_lists_only_requested_operations_and_marks_clearing() {
        for (counts, label) in [
            ((3, 0, 0), "替换 3 格"),
            ((0, 2, 0), "新增 2 格"),
            ((3, 2, 0), "替换 3 格，新增 2 格"),
            ((0, 0, 1), "清空 1 格"),
            ((10, 0, 2), "替换 10 格，清空 2 格"),
            ((0, 1, 2), "新增 1 格，清空 2 格"),
            ((10, 2, 1), "替换 10 格，新增 2 格，清空 1 格"),
        ] {
            let (actual, tone) = confirmation(counts);
            assert_eq!(actual, label);
            assert_eq!(tone == Tone::DangerSolid, counts.2 > 0);
        }
    }
}
