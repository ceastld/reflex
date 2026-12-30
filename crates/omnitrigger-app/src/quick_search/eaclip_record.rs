//! 从快搜配置触发器或轮盘。单独处理配置请求，不走动作执行、前台还原和使用记录。
use super::{
    eaclip_bindings::BindingHints, origin::Ticket, scoped_query, search_hwnd, Destination,
    QuickSearch, Results, Scope,
};
use crate::{
    eaclip::{shortcuts, Verb},
    theme::{self, button, Tone},
    wheel_workspace::chrome_picker,
};
use gpui::{prelude::*, px, AnyWindowHandle, Context, Div, Stateful, Window};
use std::cell::OnceCell;

// 只有显示 EaClip 结果时才核对组合。一次快搜中每个推荐最多检查一次，点击时再按实时配置检查。
#[derive(Default)]
pub(super) struct ShortcutKeys {
    revision: u64,
    hints: OnceCell<BindingHints>,
    menu: OnceCell<Option<&'static str>>,
    history: OnceCell<Option<&'static str>>,
}

impl ShortcutKeys {
    pub(super) fn reset(&mut self) {
        *self = Self {
            revision: self.revision.wrapping_add(1),
            ..Self::default()
        };
    }
}

#[derive(Clone, Copy)]
enum Setup {
    Record(Verb),
    Preset(Verb, &'static str),
}

impl QuickSearch {
    fn eaclip_element_id(&self, control: &str, index: usize, verb: Verb) -> gpui::SharedString {
        format!(
            "{control}-eaclip-{}-{}-{index}-{}",
            self.index.eaclip_keys.revision,
            self.input_revision,
            verb.id()
        )
        .into()
    }

    pub(super) fn eaclip_row_id(
        &self,
        index: usize,
        item: &Destination,
    ) -> Option<gpui::ElementId> {
        let verb = self.recordable_verb(item)?;
        Some(self.eaclip_element_id("row", index, verb).into())
    }

    pub(super) fn eaclip_shortcut_hint(
        &self,
        index: usize,
        item: &Destination,
        detail: &mut Option<String>,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let verb = self.recordable_verb(item)?;
        let workspace = self.workspace.upgrade()?;
        let bindings = workspace.read(cx).triggers.bindings();
        let keys = &self.index.eaclip_keys;
        let hints = keys.hints.get_or_init(|| BindingHints::new(bindings));
        if let Some(label) = hints.label(verb) {
            if let Some(text) = detail.as_mut() {
                // 原有复制、收藏等风险说明和未就绪原因保留在前。
                text.push_str(" · ");
                text.push_str(label);
            }
            return None;
        }
        let suggestion = match verb {
            Verb::FileMenu => &keys.menu,
            Verb::ClipToggle => &keys.history,
            _ => return None,
        };
        let chord = (*suggestion.get_or_init(|| shortcuts::suggestion(verb, bindings)))?;
        let shown = self.input_revision;
        let origin = self.origin_ticket.clone();
        let id = self.eaclip_element_id("preset", index, verb);
        Some(
            button(id, format!("绑定 {chord}"), Tone::Ghost, true)
                .h(px(25.))
                .px(px(6.))
                .flex_none()
                .block_mouse_except_scroll()
                .tooltip(theme::text_tooltip(
                    format!("为「{}」填入 {chord}，确认保存后生效", verb.wheel_label()).into(),
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.request_setup(
                        shown,
                        &origin,
                        index,
                        Setup::Preset(verb, chord),
                        window,
                        cx,
                    );
                })),
        )
    }

    fn recordable_verb(&self, item: &Destination) -> Option<Verb> {
        self.index
            .eaclip_shortcuts
            .recordable(&self.index.actions, item)
    }

    fn chrome_verb(&self, cx: &Context<Self>) -> Option<Verb> {
        let Results::Destinations(items) = &self.results else {
            return None;
        };
        if self.index.wheels.is_empty()
            || self.file_operation_in_progress()
            || self.record_notice.is_some()
            || self.bookmark_name_edit.is_some()
        {
            return None;
        }
        let verb = self.recordable_verb(items.get(self.selected)?)?;
        let query = self.input.read(cx).text_ref();
        (chrome_picker::supports_eaclip(verb)
            && (matches!(scoped_query(query), Some((Scope::EaClip, _)))
                || self.index.eaclip_shortcuts.protected_query(query) == Some(verb)))
        .then_some(verb)
    }

    pub(super) fn eaclip_chrome_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let verb = self.chrome_verb(cx)?;
        let shown = self.input_revision;
        let origin = self.origin_ticket.clone();
        let index = self.selected;
        let id = self.eaclip_element_id("chrome", index, verb);
        let control = button(id, "配 Chrome 轮盘", Tone::Ghost, true)
            .h(px(24.))
            .px(px(6.))
            .flex_none()
            .block_mouse_except_scroll()
            .tooltip(theme::text_tooltip(
                format!(
                    "预选「{}」，选择轮盘后可继续勾选其他动作",
                    verb.wheel_label()
                )
                .into(),
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.request_eaclip_chrome(shown, &origin, index, verb, window, cx);
            }));
        Some(control)
    }

    // 只改写快搜输入，仍由用户选择轮盘、预览并确认保存。
    pub(super) fn request_eaclip_chrome(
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
            || self.selected != index
            || self.chrome_verb(cx) != Some(verb)
        {
            return;
        }
        if self.refresh_eaclip_shortcuts(cx) {
            let query = self.input.read(cx).text();
            self.refresh_results(&query, window, cx);
            self.selected = 0;
            return;
        }
        self.fill_query(format!("Chrome轮盘: {}", verb.wheel_label()), window, cx);
        self.sync_input(window, cx);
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
        let id = self.eaclip_element_id("record", index, verb);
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
        self.request_setup(shown, origin, index, Setup::Record(verb), window, cx);
    }

    fn request_setup(
        &mut self,
        shown: u64,
        origin: &Ticket,
        index: usize,
        setup: Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Setup::Record(verb) | Setup::Preset(verb, _)) = setup;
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
            Some("请等待文件操作完成后再设置组合。".to_owned())
        } else {
            match setup {
                Setup::Record(_) => workspace.read(cx).eaclip_record_block(verb, cx),
                Setup::Preset(_, keys) => workspace.read(cx).eaclip_preset_block(verb, keys, cx),
            }
        };
        if let Some(reason) = reason {
            // 保留原来的回车目标及动作风险说明，单独在窗口顶部提示。
            let prefix = match setup {
                Setup::Record(_) => "未录制",
                Setup::Preset(..) => {
                    self.index.eaclip_keys.reset();
                    "未创建草稿"
                }
            };
            self.record_notice = Some(format!("{prefix} · {reason}"));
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
                    v.error = Some("主窗口未获得焦点，未设置组合。请重新打开快搜。".into());
                    cx.notify();
                    return;
                }
                match setup {
                    Setup::Record(_) => v.record_eaclip_shortcut(verb, cx),
                    Setup::Preset(_, keys) => v.open_eaclip_preset(verb, keys, cx),
                }
            });
        })
        .detach();
    }
}
