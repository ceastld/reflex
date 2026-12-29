use super::*;

fn presentation(tool: PanelTool) -> (Icon, &'static str) {
    match tool {
        PanelTool::SearchToggle => (Icon::Search, "显示或收起搜索窗口"),
        PanelTool::Bookmarks => (Icon::Browser, "浏览并打开书签"),
        PanelTool::ReopenList => (Icon::Clock, "先选文件夹，再重开"),
        PanelTool::OpenFavorites => (Icon::Layers, "浏览 EaClip 收藏"),
        PanelTool::SearchFavorites => (Icon::Search, "在收藏中查找"),
        PanelTool::NewNote => (Icon::Keyboard, "编辑后手动保存"),
        PanelTool::CollectSelection => (Icon::Capture, "只读选中文字，不复制"),
        PanelTool::SavePageLink => (Icon::Browser, "先核对网页标题和网址"),
        PanelTool::SaveSelectedFiles => (Icon::Grid, "先核对路径，不复制文件"),
    }
}

impl TriggerPanel {
    pub(super) fn tool_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let tools = self.tool_results();
        if tools.is_empty() {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(rgb(theme::TEXT_SOFT))
                .child("没有匹配的 EaClip 工具")
                .into_any_element();
        }
        let grid = div()
            .id("panel-items")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(GRID_PADDING))
            .grid()
            .grid_cols(COLUMNS as u16)
            .gap(px(TILE_GAP))
            .content_start()
            .children(
                tools
                    .into_iter()
                    .enumerate()
                    .map(|(slot, tool)| self.tool_tile(slot, tool, cx)),
            );
        self.smooth_scroll
            .wrap_with_handle("panel-items", grid, &self.scroll)
            .into_any_element()
    }

    fn tool_tile(&self, slot: usize, tool: PanelTool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (glyph, description) = presentation(tool);
        let issue = self.tool_issue(tool);
        let ready = issue.is_none();
        let selected = self.tool_selection == Some(slot);
        let lit = selected && ready;
        let group = SharedString::from(format!("panel-tool-{slot}"));
        let generation = self.context.generation;
        let tooltip = format!(
            "{} · {}",
            issue.unwrap_or_else(|| tool.hint()),
            tool.alias()
        );
        div()
            .id(("panel-tool", tool as u64))
            .group(group.clone())
            .h(px(TILE_HEIGHT))
            .min_w_0()
            .p(px(12.))
            .rounded(px(10.))
            .bg(rgb(if lit {
                theme::SURFACE_HI
            } else {
                theme::SURFACE
            }))
            .border_1()
            .border_color(rgb(if lit {
                theme::ACCENT
            } else if selected {
                theme::RECORD
            } else {
                theme::BORDER
            }))
            .when(lit, |el| el.shadow(vec![focus_ring()]))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(8.))
            .tooltip(theme::text_tooltip(tooltip.into()))
            .when(ready, |el| {
                el.cursor_pointer()
                    .hover(|s| {
                        s.bg(rgb(theme::SURFACE_HI))
                            .border_color(rgb(theme::ACCENT_LINE))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, _| {
                            this.press_tool(tool, generation);
                        }),
                    )
                    .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, _, _| {
                        if event.button == MouseButton::Left
                            && this.tool_press == Some((tool, generation))
                        {
                            this.tool_press = None;
                        }
                    }))
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, _| {
                            if this.tool_press == Some((tool, generation)) {
                                this.tool_press = None;
                            }
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            let input = this.search.read(cx);
                            if input.is_composing() || input.text_ref() != this.query {
                                this.tool_press = None;
                                return;
                            }
                            if let Some(request) = this.take_tool(tool, generation) {
                                this.request(request, window, cx);
                            }
                        }),
                    )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(if ready {
                        icon(glyph, 16., theme::ACCENT)
                    } else {
                        icon(Icon::Alert, 16., theme::RECORD)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tool.label()),
                    )
                    .child(slot_key(slot + 1, lit, group).when(!ready, |el| el.opacity(0.4))),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(rgb(if ready {
                        theme::TEXT_MUTED
                    } else {
                        theme::RECORD_TEXT
                    }))
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(issue.unwrap_or(description)),
            )
    }

    pub(super) fn tool_footer(&self, base: Div) -> Div {
        let tools = self.tool_results();
        let selected = self
            .tool_selection
            .and_then(|slot| tools.get(slot).copied());
        let message = match selected {
            Some(tool) => self
                .tool_issue(tool)
                .map_or_else(|| format!("回车 · {}", tool.label()), str::to_owned),
            None if tools.is_empty() => "请换个筛选词".into(),
            None if self.context.listener != Listener::Listening && !self.was_active => {
                "点击筛选框后可用键盘".into()
            }
            None => "方向键选择工具".into(),
        };
        base.child(div().flex_1().min_w_0().truncate().child(message))
            .when(
                tools.iter().any(|&tool| self.tool_issue(tool).is_none()),
                |el| el.child(hint_key("1–9")).child("按编号运行"),
            )
            .child(hint_key("Esc"))
            .child(if self.query.is_empty() {
                "返回动作"
            } else {
                "清除筛选"
            })
    }
}
