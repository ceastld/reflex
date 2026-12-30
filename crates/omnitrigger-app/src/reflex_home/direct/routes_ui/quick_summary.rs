//! 只汇总实际选中的替换行。旧格名相同，换成的用途可能因布局而异。
use super::*;

fn purpose(route: Route) -> (&'static str, &'static str) {
    match route {
        Route::EaClip(verb) => {
            let effect = match verb {
                Verb::CollectSelection => {
                    return ("只读文字收藏", "只取选中文字，不复制，核对后保存")
                }
                Verb::CollectCopy => "发送 Ctrl+C，会改写剪贴板",
                Verb::SaveSelectedFiles => "核对后只存路径，不复制文件",
                Verb::SavePageLink => "Chrome 当前页，需连接器，核对后保存",
                Verb::SaveSelectedLink => "只读一个选中网址，不复制，核对后保存",
                Verb::SaveTypedLink => "手填后确认，不自动读取剪贴板",
                Verb::CollectPage => "需 Chrome 连接器，生成文字草稿",
                Verb::NewNote => "空白文字草稿，选好收藏夹后手动保存",
                Verb::SearchFavorites => "搜索本机收藏，不读取原笔记",
                Verb::OpenFavorites => "进入本机收藏页，不读取原笔记",
                Verb::FileMenu => "桌面和资源管理器会传递选中路径",
                Verb::ClipToggle => "切换 EaClip 历史，不沿用旧参数",
                Verb::ClipShow => "打开历史，已显示时保持打开",
                Verb::SearchToggle => "显示或隐藏 EaClip 搜索",
                Verb::SearchClipboard => "只搜索 EaClip 剪贴板历史",
                Verb::Bookmarks => "需浏览器连接器和书签权限",
                Verb::Reopen => "按 EaClip 偏好重开或显示列表",
                Verb::ReopenList => "只显示最近关闭的文件夹列表",
                Verb::ClipboardMenu => "打开 EaClip 双栏剪贴板菜单",
                Verb::WindowMenu => "打开 EaClip 窗口列表，手动选择操作",
                Verb::TextMenu => "打开 EaClip 文本菜单，手动选择处理规则",
            };
            (verb.wheel_label(), effect)
        }
        Route::EditWheel => ("编辑轮盘", "编辑所在布局，不再显示原设置菜单"),
        Route::SearchPrefix => ("搜索选中", "发送选区开头到 Google 香港，文档直开"),
        Route::OpenLinks => ("打开选中网址", "单个直接打开，多个先勾选，最多 8 个"),
        Route::Chrome(command) => {
            let target = match command {
                ChromeRoute::OpenBlank => {
                    return ("新建空白标签页", "需 Chrome 连接器，保留原标签页")
                }
                ChromeRoute::CopyUrl => "复制完整网址",
                ChromeRoute::CopyMarkdown => "复制 Markdown 链接",
                ChromeRoute::CopyTitleUrl => "复制标题和网址",
            };
            (target, "需 Chrome 连接器，会改写剪贴板")
        }
        Route::ClearDesktopPage | Route::ClearDisabledHide => ("清空", "移除原入口，留出空位"),
    }
}

struct Group<'a> {
    label: &'a str,
    route: Route,
    count: usize,
    layouts: BTreeMap<Option<&'a str>, Vec<String>>,
}

impl Group<'_> {
    fn note(&self) -> Option<Verb> {
        match (self.label, self.route) {
            (
                "云笔记",
                Route::EaClip(verb @ (Verb::OpenFavorites | Verb::SearchFavorites | Verb::NewNote)),
            ) => Some(verb),
            _ => None,
        }
    }

    fn layout_summary(&self, total: usize) -> String {
        if total == 1 {
            return self
                .layouts
                .values()
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join("、");
        }
        if self.layouts.len() > 2 {
            let prefix = if self.layouts.len() == total {
                "全部 "
            } else {
                ""
            };
            return format!("{prefix}{} 个布局", self.layouts.len());
        }
        self.layouts
            .keys()
            .map(|&p| routes::layout_name(p))
            .collect::<Vec<_>>()
            .join("、")
    }

    fn target(&self) -> String {
        let target = purpose(self.route).0;
        if matches!(self.route, Route::EaClip(_)) {
            format!("EaClip · {target}")
        } else {
            target.to_owned()
        }
    }

    fn tooltip(&self) -> String {
        let mut text = format!(
            "{} → {} · {} 格\n{}",
            self.label,
            self.target(),
            self.count,
            purpose(self.route).1
        );
        if self.route == Route::SearchPrefix {
            text.push_str(
                "\n最多发送开头 128 个 UTF-16 单元。单个受支持的本地文档按完整路径打开。",
            );
        }
        for (&process, positions) in &self.layouts {
            let name = routes::layout_name(process);
            text.push_str(&format!("\n{name} · {}", positions.join("、")));
        }
        text
    }
}

fn groups<'a>(selected: &[&'a routes::Row]) -> Vec<Group<'a>> {
    // 保留实际方案中首次出现的顺序，悬停时同一布局的各个方位列在一起。
    let mut groups = Vec::<Group>::new();
    for &row in selected {
        let group = match groups
            .iter_mut()
            .find(|g| g.label == row.label && g.route == row.route)
        {
            Some(group) => group,
            None => {
                groups.push(Group {
                    label: &row.label,
                    route: row.route,
                    count: 0,
                    layouts: BTreeMap::new(),
                });
                groups.last_mut().unwrap()
            }
        };
        group.count += 1;
        group
            .layouts
            .entry(row.process.as_deref())
            .or_default()
            .push(row.route_position());
    }
    // 按布局选出不同笔记用途后，让拆开的几行仍然相邻。
    if let Some(first) = groups.iter().position(|g| g.note().is_some()) {
        groups[first..].sort_by_key(|g| g.note().is_none());
    }
    groups
}

pub(super) fn other_replacements(others: &[&routes::Row]) -> Div {
    div().flex().flex_col().gap(px(4.)).pl(px(26.)).children(
        groups(others).into_iter().enumerate().map(|(i, group)| {
            div()
                .id(("cleanup-other", i))
                .flex()
                .items_center()
                .gap(px(6.))
                .tooltip(theme::text_tooltip(group.tooltip().into()))
                .child(detail_line(format!("{} 格", group.count), theme::ACCENT).w(px(40.)))
                .child(
                    detail_line(format!("{} → {}", group.label, group.target()), theme::TEXT)
                        .w(px(250.))
                        .truncate(),
                )
                .child(
                    detail_line(purpose(group.route).1, theme::TEXT_SOFT)
                        .min_w_0()
                        .flex_1(),
                )
        }),
    )
}

impl Workspace {
    // 用途按钮和勾选区并列，一次点击只允许改变其中一项。
    fn note_choices(
        &self,
        change: &Rc<routes::Change>,
        from: Verb,
        count: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut choices = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .w(px(327.));
        for (index, (to, hint)) in [
            (Verb::OpenFavorites, "打开本机收藏页并请求聚焦搜索框。"),
            (Verb::SearchFavorites, "打开搜索窗口，初始范围为本机收藏。"),
            (Verb::NewNote, "打开空白文字草稿，不读取剪贴板。核对收藏夹后手动保存。需要 EaClip GPUI 0.34.13 或更新版。"),
        ].into_iter().enumerate() {
            let current = from == to;
            let allowed = !current && self.home.route_quick.as_deref().is_some_and(|all|
                self.home.route_filter.can_set_note_target(change, all, from, to)
            );
            let description = if current {
                format!("已选 {count} 格。{hint}")
            } else if allowed {
                format!("仅更改本行已勾选的 {count} 格。{hint}")
            } else {
                "该用途与当前布局的其他格冲突或不可用。可按布局分别核对。".to_owned()
            };
            let draft = change.clone();
            let picks = self.home.route_picks.clone();
            choices = choices.child(
                small(button((from.id(), index), to.wheel_label(), Tone::Secondary, current || allowed))
                    .h(px(24.))
                    .when(current, |button| button
                        .cursor(gpui::CursorStyle::Arrow)
                        .bg(theme::rgb(theme::ACCENT_BG))
                        .border_color(theme::rgb(theme::ACCENT_LINE))
                        .text_color(theme::rgb(theme::ACCENT)))
                    .tooltip(theme::text_tooltip(description.into()))
                    .when(allowed, |button|button.on_click(cx.listener(move |this, _, _, cx| {
                        this.set_quick_note_target(&draft, &picks, from, to, cx);
                    })))
            );
        }
        choices
    }

    pub(super) fn quick_summary(
        &self,
        change: &Rc<routes::Change>,
        visible: &[&routes::Row],
        selected: &[&routes::Row],
        cx: &mut Context<Self>,
    ) -> Div {
        let layouts = visible
            .iter()
            .map(|row| row.process.as_deref())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let chosen = groups(selected);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .children(groups(visible).into_iter().enumerate().map(|(i, group)| {
                let picked = chosen
                    .iter()
                    .find(|g| g.label == group.label && g.route == group.route);
                let count = picked.map_or(0, |g| g.count);
                let amount = if count == group.count {
                    format!("{count} 格")
                } else if count == 0 {
                    "保留".into()
                } else {
                    format!("{count}/{}", group.count)
                };
                let hint = match picked {
                    None => format!(
                        "保留原动作，点击重新勾选这 {} 格。\n{}",
                        group.count,
                        group.tooltip()
                    ),
                    Some(p) if count < group.count => format!(
                        "点击勾选本组全部 {} 格。当前仅替换以下格子。\n{}",
                        group.count,
                        p.tooltip()
                    ),
                    Some(_) => format!("点击取消勾选，保留本组原动作。\n{}", group.tooltip()),
                };
                let draft = change.clone();
                let picks = self.home.route_picks.clone();
                let label = group.label.to_owned();
                let route = group.route;
                let line = div()
                    .h(px(31.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(theme::rgb(theme::DIVIDER));
                let toggle = div()
                    .id(("route-quick-summary", i))
                    .h_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(3.))
                    .cursor_pointer()
                    .hover(|el| el.bg(theme::rgb(theme::SURFACE_HI)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_quick_group(&draft, &picks, &label, route, cx);
                    }))
                    .tooltip(theme::text_tooltip(hint.into()))
                    .child(picker::mark(count, group.count))
                    .child(
                        detail_line(
                            amount,
                            if count == 0 {
                                theme::TEXT_MUTED
                            } else {
                                theme::ACCENT
                            },
                        )
                        .flex_none()
                        .w(px(34.)),
                    )
                    .child(
                        detail_line(group.label.to_owned(), theme::TEXT_SOFT)
                            .w(px(72.))
                            .truncate(),
                    )
                    .child(detail_line("→", theme::TEXT_MUTED).flex_none());
                let location = detail_line(
                    picked.unwrap_or(&group).layout_summary(layouts),
                    theme::TEXT_MUTED,
                )
                .flex_1()
                .min_w_0()
                .truncate();
                if let Some(from) = group.note().filter(|_| count > 0) {
                    return line
                        .child(
                            toggle
                                .flex_none()
                                .child(detail_line("EaClip", theme::TEXT).w(px(52.))),
                        )
                        .child(self.note_choices(change, from, count, cx))
                        .child(location);
                }
                line.child(
                    toggle
                        .flex_1()
                        .child(
                            detail_line(
                                group.target(),
                                if count > 0 {
                                    theme::TEXT
                                } else {
                                    theme::TEXT_MUTED
                                },
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .w(px(132.))
                            .truncate(),
                        )
                        .child(
                            detail_line(purpose(group.route).1, theme::TEXT_SOFT)
                                .w(px(236.))
                                .truncate(),
                        )
                        .child(location),
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::WheelPosition;

    fn row(label: &str, route: Route, process: Option<&str>, sector: u8) -> routes::Row {
        routes::Row {
            label: label.into(),
            route,
            process: process.map(String::from),
            added: false,
            position: WheelPosition {
                ring: 0,
                sector,
                sectors: 8,
                half_step: false,
            },
        }
    }

    #[test]
    fn groups_only_selected_cells_by_both_original_label_and_effective_target() {
        let link = Route::EaClip(Verb::SaveSelectedLink);
        let general = row("网页收藏", link, None, 0);
        let desktop = row(
            "网页收藏",
            Route::EaClip(Verb::SaveTypedLink),
            Some("@desktop"),
            1,
        );
        let app = row("网页收藏", link, Some("editor.exe"), 2);
        let alias = row("收藏", link, Some("other.exe"), 3);
        let selected = groups(&[&app, &desktop, &general, &alias]);
        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0].count, 2);
        assert_eq!(selected[0].layout_summary(4), "通用布局、editor.exe");
        assert_eq!(selected[1].layout_summary(4), "桌面");
        assert!(selected[1].tooltip().contains("手动收藏网址"));
        assert_eq!(selected[2].label, "收藏");
        let subset = groups(&[&general, &desktop]);
        assert_eq!(subset[0].count, 1);
        assert!(!subset[0].tooltip().contains("editor.exe"));
    }

    #[test]
    fn note_choices_stay_together_when_split_by_layout() {
        let open = row("云笔记", Route::EaClip(Verb::OpenFavorites), None, 1);
        let link = row(
            "网页收藏",
            Route::EaClip(Verb::SaveTypedLink),
            Some("@desktop"),
            2,
        );
        let new = row(
            "云笔记",
            Route::EaClip(Verb::NewNote),
            Some("editor.exe"),
            1,
        );
        let sections = groups(&[&open, &link, &new]);
        assert_eq!(sections[0].note(), Some(Verb::OpenFavorites));
        assert_eq!(sections[1].note(), Some(Verb::NewNote));
        assert_eq!(sections[2].label, "网页收藏");
    }

    #[test]
    fn note_buttons_require_the_original_label_and_a_known_note_target() {
        let mut note = row("云笔记", Route::EaClip(Verb::OpenFavorites), None, 0);
        for verb in [Verb::OpenFavorites, Verb::SearchFavorites, Verb::NewNote] {
            note.route = Route::EaClip(verb);
            assert_eq!(groups(&[&note])[0].note(), Some(verb));
        }
        note.label = "自定义笔记".into();
        assert_eq!(groups(&[&note])[0].note(), None);
        note.label = "云笔记".into();
        note.route = Route::EaClip(Verb::FileMenu);
        assert_eq!(groups(&[&note])[0].note(), None);
    }

    #[test]
    fn one_layout_can_contribute_multiple_positions() {
        let reopen = Route::EaClip(Verb::Reopen);
        let inner = row("重开", reopen, Some("@desktop"), 0);
        let mut outer = row("重开", reopen, Some("@desktop"), 4);
        outer.position.ring = 2;
        let selected = groups(&[&inner, &outer]);
        assert_eq!(selected[0].count, 2);
        assert_eq!(selected[0].layout_summary(1), "内圈正上 1/8、外圈正下 5/8");
        assert!(selected[0].tooltip().contains("内圈正上 1/8、外圈正下 5/8"));
    }

    #[test]
    fn copy_warnings_are_specific_to_the_selected_action() {
        for route in [
            Route::EaClip(Verb::CollectCopy),
            Route::Chrome(ChromeRoute::CopyUrl),
            Route::Chrome(ChromeRoute::CopyMarkdown),
            Route::Chrome(ChromeRoute::CopyTitleUrl),
        ] {
            assert!(purpose(route).1.contains("改写剪贴板"));
        }
        assert!(purpose(Route::EaClip(Verb::CollectSelection))
            .1
            .contains("不复制"));
        assert!(purpose(Route::EaClip(Verb::SaveSelectedFiles))
            .1
            .contains("只存路径"));
        assert!(purpose(Route::EaClip(Verb::SavePageLink))
            .1
            .contains("需连接器"));
    }
}
