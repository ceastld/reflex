//! 从快搜录制触发器。单独处理配置请求，不走动作执行、前台还原和使用记录。
use super::{origin::Ticket, search_hwnd, Destination, QuickSearch, Results};
use crate::{
    eaclip::Verb,
    theme::{self, button, Tone},
};
use gpui::{prelude::*, px, AnyWindowHandle, Context, Div, Stateful, Window};

impl QuickSearch {
    fn recordable_verb(&self, item: &Destination) -> Option<Verb> {
        self.index
            .eaclip_shortcuts
            .recordable(&self.index.actions, item)
    }

    pub(super) fn eaclip_record_button(
        &self,
        index: usize,
        item: &Destination,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let verb = self.recordable_verb(item)?;
        let shown = self.input_revision;
        let origin = self.origin_ticket.clone();
        // 跨帧时 GPUI 按元素 ID 保留按下状态。换动作或改写输入后不能复用。
        let id = gpui::SharedString::from(format!("record-eaclip-{shown}-{index}-{}", verb.id()));
        Some(
            button(id, "录制触发", Tone::Ghost, true)
                .h(px(25.))
                .px(px(6.))
                .flex_none()
                // 在按钮按下再移到行内松开时，父行也不能收到运行点击。
                .block_mouse_except_scroll()
                .tooltip(theme::text_tooltip(
                    format!(
                        "Alt+Enter 为「{}」录制新组合，保存后生效",
                        verb.wheel_label()
                    )
                    .into(),
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // 无论能否开始录制，点击按钮都不能冒泡到运行入口。
                    cx.stop_propagation();
                    this.request_eaclip_record(shown, &origin, index, verb, window, cx);
                })),
        )
    }

    pub(super) fn record_selected_eaclip(
        &mut self,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Results::Destinations(items) = &self.results else {
            return false;
        };
        let Some(verb) = items
            .get(self.selected)
            .and_then(|item| self.recordable_verb(item))
        else {
            return false;
        };
        if !held {
            self.request_eaclip_record(
                self.input_revision,
                &self.origin_ticket.clone(),
                self.selected,
                verb,
                window,
                cx,
            );
        }
        true
    }

    pub(super) fn request_eaclip_record(
        &mut self,
        shown: u64,
        origin: &Ticket,
        index: usize,
        verb: Verb,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !origin.current()
            || !self.current_result(shown, cx)
            || !matches!(&self.results, Results::Destinations(items)
                if items.get(index).and_then(|item| self.recordable_verb(item)) == Some(verb))
        {
            return;
        }
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        if self
            .index
            .eaclip_shortcuts
            .refresh(workspace.read(cx), self.action_target.is_some())
        {
            let query = self.input.read(cx).text();
            self.refresh_results(&query, window, cx);
            self.selected = 0;
            return;
        }
        let reason = if self.file_operation_in_progress() {
            Some("请等待文件操作完成再录制。".to_owned())
        } else {
            workspace.read(cx).eaclip_record_block(verb, cx)
        };
        if let Some(reason) = reason {
            // 保留原来的回车目标及动作风险说明，单独在窗口顶部提示。
            self.record_notice = Some(format!("未录制 · {reason}"));
            cx.notify();
            return;
        }
        if !search_hwnd(window).is_some_and(omnitrigger_windows::is_foreground_window) {
            return;
        }
        let search = gpui::Window::window_handle(window).window_id();
        let origin = origin.clone();
        let main = workspace.read(cx).main_window;
        window.remove_window();
        cx.spawn(async move |_, cx| {
            // 先显示录制界面。快搜已重新打开、主窗口不可见或失焦时，不能在后台拦截输入。
            let current = |v: &crate::Workspace| {
                origin.current()
                    && v.quick_search
                        .is_some_and(|handle| AnyWindowHandle::from(handle).window_id() == search)
            };
            if !workspace.read_with(cx, |v, _| current(v)).unwrap_or(false) {
                return;
            }
            let Ok(Some(hwnd)) = main.update(cx, |_, window, _| {
                crate::reveal_workspace_window(window);
                search_hwnd(window)
            }) else {
                return;
            };
            let _ = workspace.update(cx, |v, cx| {
                if !current(v) {
                    return;
                }
                if !omnitrigger_windows::is_foreground_window(hwnd) {
                    v.error = Some("主窗口未获得焦点，未开始录制。请重新打开快搜。".into());
                    cx.notify();
                    return;
                }
                v.record_eaclip_shortcut(verb, cx);
            });
        })
        .detach();
    }
}
