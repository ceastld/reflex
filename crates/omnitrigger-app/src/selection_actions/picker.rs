//! 多个网址由用户逐项勾选。窗口只保留用于展示的标签，返回原列表下标。
use super::links::Link;
use crate::assets::Icon;
use crate::local_action::MAX_OPEN_URLS;
use crate::theme::{self, button, icon, rgb, Tone};
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, FocusHandle, FontWeight, KeyDownEvent,
    ScrollHandle, SharedString, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
};
use std::sync::mpsc::Sender;

const ROW_HEIGHT: f32 = 44.;

struct Selection {
    checked: Vec<bool>,
    reply: Option<Sender<Vec<usize>>>,
}

impl Selection {
    fn new(count: usize, reply: Sender<Vec<usize>>) -> Result<Self, String> {
        if !(2..=MAX_OPEN_URLS).contains(&count) {
            return Err(format!("网页选择窗口需要 2 至 {MAX_OPEN_URLS} 个网址。"));
        }
        Ok(Self {
            checked: vec![false; count],
            reply: Some(reply),
        })
    }

    fn toggle(&mut self, index: usize) {
        self.checked[index] = !self.checked[index];
    }

    fn finish(&mut self, confirm: bool) -> bool {
        let indices = if confirm {
            let selected: Vec<_> = self
                .checked
                .iter()
                .enumerate()
                .filter_map(|(i, &checked)| checked.then_some(i))
                .collect();
            if selected.is_empty() {
                return false;
            }
            selected
        } else {
            Vec::new()
        };
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(indices);
        }
        true
    }
}

pub(super) struct Picker {
    labels: Vec<SharedString>,
    selection: Selection,
    cursor: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

pub(super) fn open(
    links: Vec<Link>,
    reply: Sender<Vec<usize>>,
    cx: &mut App,
) -> Result<WindowHandle<Picker>, String> {
    let selection = Selection::new(links.len(), reply)?;
    let height = 168. + ROW_HEIGHT * links.len() as f32;
    let bounds = Bounds::centered(None, size(px(560.), px(height)), cx);
    let labels = links.into_iter().map(|link| link.label.into()).collect();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Reflex · 打开网页".into()),
                ..Default::default()
            }),
            is_resizable: false,
            is_minimizable: false,
            focus: true,
            app_id: Some("OmniTrigger.LinkPicker".into()),
            ..Default::default()
        },
        |window, cx| {
            let picker = cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window);
                Picker {
                    labels,
                    selection,
                    cursor: 0,
                    focus,
                    scroll: ScrollHandle::new(),
                }
            });
            let closing = picker.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = closing.update(cx, |picker, _| picker.selection.finish(false));
                true
            });
            picker
        },
    )
    .map_err(|_| "无法打开网页选择窗口。".into())
}

impl Picker {
    fn finish(&mut self, confirm: bool, window: &mut Window) {
        if self.selection.finish(confirm) {
            window.remove_window();
        }
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        self.cursor = index;
        self.selection.toggle(index);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.finish(false, window),
            "enter" if !event.is_held => self.finish(true, window),
            "space" if !event.is_held => self.toggle(self.cursor, cx),
            "up" | "down" => {
                self.cursor = if event.keystroke.key == "up" {
                    self.cursor.saturating_sub(1)
                } else {
                    (self.cursor + 1).min(self.labels.len() - 1)
                };
                self.scroll.scroll_to_item(self.cursor);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.selection.checked.iter().filter(|&&v| v).count();
        let mut rows = div()
            .id("link-picker-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (index, label) in self.labels.iter().enumerate() {
            let checked = self.selection.checked[index];
            let check = div()
                .size(px(18.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(if checked {
                    theme::ACCENT
                } else {
                    theme::BORDER_HI
                }))
                .when(checked, |el| {
                    el.bg(rgb(theme::ACCENT))
                        .child(icon(Icon::Check, 14., theme::ON_ACCENT))
                });
            rows = rows.child(
                div()
                    .id(("link-picker-row", index))
                    .h(px(ROW_HEIGHT))
                    .px(px(12.))
                    .flex()
                    .gap(px(12.))
                    .items_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if index == self.cursor {
                        theme::ACCENT_LINE
                    } else {
                        theme::BACKGROUND
                    }))
                    .when(checked, |el| el.bg(rgb(theme::SELECTED)))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(theme::SURFACE_HI)))
                    .when(label.chars().count() > 52, |el| {
                        el.tooltip(theme::text_tooltip(label.clone()))
                    })
                    .child(check)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .child(label.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus.focus(window);
                        this.toggle(index, cx);
                    })),
            );
        }
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .font_family(theme::UI_FONT)
            .bg(rgb(theme::BACKGROUND))
            .text_color(rgb(theme::TEXT))
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon(Icon::Browser, 20., theme::ACCENT))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(17.))
                            .child("选择要打开的网页"),
                    )
                    .child(crate::caption(format!(
                        "已选 {count} / {}",
                        self.labels.len()
                    ))),
            )
            .child(
                crate::caption("按原文顺序打开。列表隐藏查询参数和页内锚点，打开时保留完整网址。")
                    .flex_none(),
            )
            .child(rows)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::caption("↑ ↓ 移动 · 空格勾选 · Enter 打开 · Esc 取消").flex_1())
                    .child(
                        button("link-picker-cancel", "取消", Tone::Secondary, true)
                            .on_click(cx.listener(|this, _, window, _| this.finish(false, window))),
                    )
                    .child(
                        button("link-picker-open", "打开所选", Tone::Primary, count > 0).when(
                            count > 0,
                            |el| {
                                el.on_click(
                                    cx.listener(|this, _, window, _| this.finish(true, window)),
                                )
                            },
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// 单独运行，勾选第 2、4 项并点“打开所选”。只检查回执，不调用浏览器。
    #[cfg(windows)]
    #[test]
    #[ignore = "需要交互式 Windows 桌面"]
    fn isolated_link_picker() {
        use std::time::{Duration, Instant};

        let links = [
            "docs.example.test/start",
            "example.test/中文指南",
            "news.example.test/today",
            "example.test/search?q=demo#test",
            "docs.example.test/guide/long-path-for-checking-the-window-layout/first-section/second-section/third-section/fourth-section",
            "example.test/帮助/常见问题",
            "example.test/projects",
            "example.test/contact",
        ]
        .into_iter()
        .enumerate()
        .map(|(index, address)| Link {
            url: format!("https://{address}"),
            label: format!("{}. https://{}", index + 1, if index == 3 { "example.test/search?…#…" } else { address }),
        })
        .collect();
        eprintln!("请在 120 秒内勾选第 2、4 项并点“打开所选”。此测试不会打开网址。");
        let (reply, receiver) = mpsc::channel();
        gpui::Application::new()
            .with_assets(crate::Assets)
            .run(move |cx| {
                let window = open(links, reply, cx).expect("创建网页选择测试窗口");
                cx.spawn(async move |cx| {
                    let deadline = Instant::now() + Duration::from_secs(120);
                    while Instant::now() < deadline && window.update(cx, |_, _, _| ()).is_ok() {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                    }
                    let _ = cx.update(|cx| cx.quit());
                })
                .detach();
            });
        let selected = receiver.try_recv().expect("网页选择超时或未收到确认");
        assert_eq!(selected, [1, 3], "请只勾选第 2、4 项并确认");
    }

    #[test]
    fn empty_confirmation_waits_and_final_choice_follows_original_order_once() {
        let (tx, rx) = mpsc::channel();
        let mut selection = Selection::new(8, tx).unwrap();
        assert!(!selection.finish(true));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
        for index in [7, 3, 1, 3] {
            selection.toggle(index);
        }
        assert!(selection.finish(true));
        selection.finish(false);
        assert_eq!(rx.try_recv().unwrap(), [1, 7]);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn cancellation_discards_checks_and_invalid_list_sizes_never_open() {
        for count in [0, 1, 9] {
            assert!(Selection::new(count, mpsc::channel().0).is_err());
        }
        let (tx, rx) = mpsc::channel();
        let mut selection = Selection::new(2, tx).unwrap();
        selection.toggle(0);
        assert!(selection.finish(false));
        assert!(rx.try_recv().unwrap().is_empty());
    }
}
