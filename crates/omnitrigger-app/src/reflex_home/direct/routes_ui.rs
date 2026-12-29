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

mod cleanup;
mod extras;
mod picker;
mod quick;
mod quick_summary;
mod remaining;

fn confirmation((replaced, added, cleared): (usize, usize, usize)) -> (String, Tone) {
    if replaced + added + cleared == 0 {
        return ("保存所选".into(), Tone::Primary);
    }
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
    fn route_position(&self) -> String {
        let p = self.position;
        let ring = RING_NAMES[usize::from(p.ring)];
        let direction = direction_name(p.sector, (p.sectors, p.half_step));
        format!("{ring}{direction} {}/{}", p.sector + 1, p.sectors)
    }

    fn route_cell(&self) -> Div {
        let position = self.route_position();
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
        if let Route::EaClip(
            verb @ (Verb::CollectCopy | Verb::CollectSelection | Verb::SaveSelectedFiles),
        ) = self.route
        {
            let label = if verb == Verb::CollectSelection {
                "只读文字收藏"
            } else {
                verb.wheel_label()
            };
            return detail_line(format!("{label} · {position}"), theme::TEXT)
                .flex_none()
                .w(px(191.));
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
            .w(px(119.))
            .flex()
            .flex_col()
            .child(detail_line(name, color))
            .child(detail_line(action, theme::TEXT))
            .child(detail_line(position, theme::TEXT_MUTED))
    }
}

impl Workspace {
    fn layout_rows(
        &self,
        change: &Rc<routes::Change>,
        rows: &[routes::Row],
        cx: &mut Context<Self>,
    ) -> Div {
        let mut layouts: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (i, row) in rows.iter().enumerate() {
            layouts
                .entry(row.process.as_deref())
                .or_default()
                .push((i, row));
        }
        let mut list = div().flex().flex_col();
        let multiple = layouts.len() > 1;
        for (index, (process, mut rows)) in layouts.into_iter().enumerate() {
            let name = routes::layout_name(process);
            let first = rows[0].0;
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
                        .w(px(94.))
                        .truncate()
                        .id(("route-layout", index))
                        .tooltip(theme::text_tooltip(name.to_owned().into())),
                )
                .when(multiple, |el| {
                    let draft = change.clone();
                    let picks = self.home.route_picks.clone();
                    let hint = format!("勾选原方案中「{name}」的 {} 格，保留该布局已勾选的补充项，取消其他布局的勾选。", rows.len());
                    el.child(
                        detail_line("只选", theme::ACCENT)
                            .id(("route-only", first))
                            .flex_none()
                            .px(px(4.))
                            .py(px(3.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::rgb(theme::ACCENT_BG)))
                            .tooltip(theme::text_tooltip(hint.into()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_route_layout(&draft, &picks, first, cx)
                            })),
                    )
                });
            rows.sort_by_key(|(_, row)| match row.route {
                Route::SearchPrefix => 0,
                Route::OpenLinks => 1,
                Route::EaClip(Verb::Bookmarks) => 2,
                Route::EaClip(Verb::FileMenu) => 3,
                Route::EaClip(
                    Verb::CollectCopy | Verb::CollectSelection | Verb::SaveSelectedFiles,
                ) => 5,
                Route::EaClip(
                    Verb::SavePageLink | Verb::SaveSelectedLink | Verb::SaveTypedLink,
                ) => 6,
                Route::EditWheel => 7,
                Route::EaClip(Verb::NewNote | Verb::SearchFavorites | Verb::OpenFavorites) => 8,
                Route::EaClip(_) => 4,
                Route::ClearDesktopPage => 9,
                Route::ClearDisabledHide => 10,
                Route::Chrome(_) => 11,
            });
            let split = rows.partition_point(|(_, row)| !matches!(row.route, Route::Chrome(_)));
            let mut cells = div().flex_1().min_w_0().flex().flex_col().gap(px(6.));
            for group in [&rows[..split], &rows[split..]] {
                if !group.is_empty() {
                    cells = cells.child(
                        div().flex().flex_wrap().gap(px(6.)).children(
                            group
                                .iter()
                                .map(|(i, row)| self.layout_choice(change, *i, row, cx)),
                        ),
                    );
                }
            }
            if let Some(extra) = self.extra_layout_choices(change, process, cx) {
                cells = cells.child(extra);
            }
            list = list.child(line.child(cells));
        }
        list
    }

    fn route_details(rows: &[&routes::Row], added: usize) -> (&'static str, Div) {
        if rows.is_empty() {
            return ("未选中", div());
        }
        let has = |route| rows.iter().any(|row| row.route == route);
        let edit = has(Route::EditWheel);
        let selection = has(Route::SearchPrefix) || has(Route::OpenLinks);
        let blank = has(Route::Chrome(ChromeRoute::OpenBlank));
        let copy_page = rows.iter().any(|row| {
            matches!(
                row.route,
                Route::Chrome(
                    ChromeRoute::CopyUrl | ChromeRoute::CopyMarkdown | ChromeRoute::CopyTitleUrl
                )
            )
        });
        let eaclip = rows.iter().any(|row| matches!(row.route, Route::EaClip(_)));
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
            (
                Verb::NewNote,
                "新建空白笔记需 EaClip GPUI 0.34.13 或更新版，请核对收藏夹并手动保存。",
            ),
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
        let text = rows
            .iter()
            .filter(|row| row.route == Route::EaClip(Verb::CollectSelection))
            .count();
        if text > 0 {
            hints = hints.child(detail_line(
                format!("只读文字收藏（{text} 格）· 保留「选中收藏」格名。只取完整文字，不改写剪贴板，读取失败时取消。在 EaClip 确认保存。"),
                theme::TEXT_SOFT,
            ));
        }
        if has(Route::EaClip(Verb::SaveSelectedFiles)) {
            hints = hints.child(detail_line(
                "收藏选中文件 · 在 Reflex 核对后保存本机文件或文件夹的路径，每项一条。不复制文件，不改写剪贴板。",
                theme::TEXT_SOFT,
            ));
        }
        let copy = rows
            .iter()
            .filter(|row| row.route == Route::EaClip(Verb::CollectCopy))
            .count();
        if copy > 0 {
            hints = hints.child(
                detail_line(
                    format!(
                        "复制选区收藏（{copy} 格）· {}",
                        chrome_links::COLLECT_COPY_HINT
                    ),
                    theme::RECORD,
                )
                .font_weight(FontWeight::SEMIBOLD),
            );
        }
        if has(Route::EaClip(Verb::SaveTypedLink)) {
            hints = hints.child(detail_line(
                "桌面「网页收藏」改为手动填写网址，可选填标题和选择文件夹。不自动读取剪贴板、选区或网页，点击保存才写入日常 EaClip。",
                theme::TEXT_SOFT,
            ));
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
                let Some(row) = rows.iter().find(|row| row.route == route) else {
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
        if rows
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
        title: &str,
        change: &Rc<routes::Change>,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = change.effective_rows(&self.home.route_picks);
        let picks = &self.home.route_picks;
        let selected = picks.all_selected(&rows);
        if let Some(cleanup) = &self.home.settings_cleanup {
            return self.settings_cleanup_card(change, cleanup, &selected, cx);
        }
        if let Some(all) = self
            .home
            .route_quick
            .as_deref()
            .filter(|_| self.home.route_previous.is_some())
        {
            return self.quick_review_card(change, &selected, all, cx);
        }
        let original_count = picks.selected_rows(&rows).len();
        let layout_count = selected
            .iter()
            .map(|r| r.process.as_deref())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let also = picks
            .extra
            .as_ref()
            .map(|extra| format!("，另选 {}/{} 格", extra.selected.len(), extra.rows.len()))
            .unwrap_or_default();
        let counts @ (_, added, cleared) = routes::Row::counts(selected.iter().copied());
        let list = self.layout_rows(change, &rows, cx);
        let (target, hints) = Self::route_details(&selected, added);
        let (label, tone) = confirmation(counts);
        let problem = self.check_route_review(change).err();
        let enabled = problem.is_none();
        let picks = self.home.route_picks.clone();
        let draft = change.clone();
        let save = button("routes-save", label, tone, enabled).when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.finish_route_review(&draft, &picks, true, cx);
            }))
        });
        let picks = self.home.route_picks.clone();
        let draft = change.clone();
        let local = self.active_local().is_some();
        let exit = if local {
            "取消核对"
        } else {
            "放弃方案"
        };
        let cancel = button("routes-discard", exit, Tone::Ghost, true).on_click(
            cx.listener(move |this, _, _, cx| this.finish_route_review(&draft, &picks, false, cx)),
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
                            .child(title.to_owned()),
                    )
                    .child(detail_line(target, theme::ACCENT).flex_none()),
            )
            .child(detail_line(
                if local {
                    format!("轮盘「{}」 · 已选 {original_count}/{} 格，涉及 {layout_count} 个布局。未选项可以稍后继续核对。", change.before.name,change.rows.len())
                } else { format!(
                    "轮盘「{}」 · 原方案已选 {original_count}/{} 格{also}，涉及 {layout_count} 个布局。呼出方式和快捷键不变。",
                    change.before.name,
                    change.rows.len()
                ) },
                theme::TEXT_SOFT,
            ))
            .when_some(self.extra_header(change, &selected, cx), |el, header| el.child(header))
            .when(change.rows.len() > 1, |el| el.child(self.route_groups(change, &rows, cx)))
            .when_some(self.extra_groups(change, cx), |el, groups| el.child(groups))
            .child(list)
            .when(!local && !selected.is_empty() && original_count < change.rows.len(), |el| {
                el.child(detail_line("未选的格子保持原样。保存后本次方案结束。", theme::TEXT_SOFT))
            })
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
            ((0, 0, 0), "保存所选"),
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
