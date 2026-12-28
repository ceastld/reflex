//! 只核对已捕获的网页。窗口不接触宿主，网址也不从界面回传。
use super::page_link::{valid_title, Decision, Folder, Prompt};
use crate::{
    caption,
    message_input::MessageInput,
    theme::{self, button, rgb, small, Tone},
};
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Div, Entity, Focusable, FontWeight,
    KeyDownEvent, SharedString, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
};
use std::{
    sync::mpsc::{Receiver, Sender, TryRecvError},
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const PAGE_SIZE: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Root,
    Choosing,
    Folder(usize),
}

struct Form {
    request: Option<Sender<Decision>>,
    folders: Option<Result<Vec<Folder>, String>>,
    place: Place,
}

impl Form {
    fn new(request: Sender<Decision>) -> Self {
        Self {
            request: Some(request),
            folders: None,
            place: Place::Root,
        }
    }

    // 进入选择页即撤销默认根目录。加载失败后也必须显式选回根目录。
    fn browse(&mut self) -> bool {
        let Some(request) = &self.request else {
            return false;
        };
        if self.place == Place::Choosing {
            return false;
        }
        self.place = Place::Choosing;
        if self.folders.is_some() {
            return false;
        }
        if request.send(Decision::LoadFolders).is_err() {
            self.folders = Some(Err("连接已断开".into()));
            return false;
        }
        true
    }

    fn folder(&self, index: usize) -> Option<&Folder> {
        self.folders.as_ref()?.as_ref().ok()?.get(index)
    }

    fn select(&mut self, index: Option<usize>) {
        if self.place != Place::Choosing || self.folders.is_none() {
            return;
        }
        self.place = match index {
            None => Place::Root,
            Some(i) if self.folder(i).is_some() => Place::Folder(i),
            _ => return,
        };
    }

    fn save(&mut self, title: &str) -> bool {
        if !valid_title(title) {
            return false;
        }
        let parent_id = match self.place {
            Place::Choosing => return false,
            Place::Root => None,
            Place::Folder(i) => {
                let Some(folder) = self.folder(i) else {
                    return false;
                };
                Some(folder.id.clone())
            }
        };
        self.finish(Decision::Save {
            title: title.trim().to_owned(),
            parent_id,
        })
    }

    fn finish(&mut self, decision: Decision) -> bool {
        let Some(request) = self.request.take() else {
            return false;
        };
        let _ = request.send(decision);
        true
    }
}

fn matching_folders<'a>(folders: &'a [Folder], query: &str) -> Vec<(usize, &'a Folder)> {
    let query = query.trim().to_lowercase();
    folders
        .iter()
        .enumerate()
        .filter(|(_, folder)| query.is_empty() || folder.label.to_lowercase().contains(&query))
        .collect()
}

// 超长查询参数可能没有断词点。仅给等宽预览换行，不截断、不修改发送的网址。
fn preview_url(url: &str) -> String {
    let mut text = String::with_capacity(url.len());
    let mut column = 0;
    for segment in url.split_inclusive(['/', '?', '&', '#']) {
        let width = segment.width();
        if column > 0 && width <= 60 && column + width > 60 {
            text.push('\n');
            column = 0;
        }
        for part in segment.graphemes(true) {
            let width = part.width();
            if column + width > 60 {
                text.push('\n');
                column = 0;
            }
            text.push_str(part);
            column += width;
        }
    }
    text
}

pub(super) struct Review {
    form: Form,
    url: SharedString,
    title: Entity<MessageInput>,
    filter: Entity<MessageInput>,
    replies: Receiver<Result<Vec<Folder>, String>>,
    page: usize,
}

pub(super) fn open(prompt: Prompt, cx: &mut App) -> Result<WindowHandle<Review>, String> {
    open_window(prompt, true, cx)
}

fn open_window(prompt: Prompt, show: bool, cx: &mut App) -> Result<WindowHandle<Review>, String> {
    let bounds = Bounds::centered(None, size(px(568.), px(500.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Reflex · 保存网页到 EaClip".into()),
                ..Default::default()
            }),
            is_resizable: false,
            is_minimizable: false,
            show,
            focus: show,
            app_id: Some("OmniTrigger.LinkReview".into()),
            ..Default::default()
        },
        |window, cx| {
            let review = cx.new(|cx| Review::new(prompt, window, cx));
            let closing = review.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = closing.update(cx, |this, _| this.form.finish(Decision::Cancel));
                true
            });
            review
        },
    )
    .map_err(|_| "无法打开网页收藏核对窗口。".into())
}

impl Review {
    fn new(prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| {
            let mut input =
                MessageInput::new(cx).with_character_limit(prompt.title.chars().count().max(8192));
            input.set_placeholder("输入网页标题");
            input.set_text(prompt.title, cx);
            input
        });
        let filter = cx.new(|cx| {
            let mut input = MessageInput::new(cx);
            input.set_placeholder("筛选文件夹");
            input
        });
        cx.observe(&title, |_, _, cx| cx.notify()).detach();
        cx.observe(&filter, |this, _, cx| {
            this.page = 0;
            cx.notify();
        })
        .detach();
        title.read(cx).focus_handle(cx).focus(window);
        Self {
            form: Form::new(prompt.request),
            url: preview_url(&prompt.url).into(),
            title,
            filter,
            replies: prompt.folders,
            page: 0,
        }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.browse() {
            cx.spawn(async move |this, cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let waiting = this.update(cx, |this, cx| {
                    let result = match this.replies.try_recv() {
                        Ok(result) => result,
                        Err(TryRecvError::Empty) => return true,
                        Err(TryRecvError::Disconnected) => Err("连接已断开".into()),
                    };
                    this.form.folders = Some(result);
                    cx.notify();
                    false
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            })
            .detach();
        }
        self.filter.read(cx).focus_handle(cx).focus(window);
        cx.notify();
    }

    fn select(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.form.select(index);
        self.title.read(cx).focus_handle(cx).focus(window);
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &App) {
        let title = self.title.read(cx);
        if !title.is_composing() && self.form.save(title.text_ref()) {
            window.remove_window();
        }
    }

    fn cancel(&mut self, window: &mut Window) {
        self.form.finish(Decision::Cancel);
        window.remove_window();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.cancel(window);
            cx.stop_propagation();
        }
    }

    fn folder_list(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = div().flex_1().min_h_0().flex().flex_col().gap(px(4.));
        let folders = match &self.form.folders {
            None => return rows.child("正在读取 EaClip 收藏文件夹…"),
            Some(Err(_)) => return rows.child("读取文件夹失败。请选择根目录，或取消后重试。"),
            Some(Ok(folders)) => folders,
        };
        let matches = matching_folders(folders, self.filter.read(cx).text_ref());
        if matches.is_empty() {
            return rows.child(if folders.is_empty() {
                "暂无文件夹，可保存到根目录。"
            } else {
                "没有匹配的文件夹。"
            });
        }
        let pages = matches.len().div_ceil(PAGE_SIZE);
        let page = self.page.min(pages - 1);
        for &(index, folder) in matches.iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
            let label = SharedString::from(folder.label.clone());
            rows =
                rows.child(
                    div()
                        .id(("link-folder", index))
                        .cursor_pointer()
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .truncate()
                        .hover(|el| el.bg(rgb(theme::SURFACE_HI)))
                        .tooltip(theme::text_tooltip(label.clone()))
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(Some(index), window, cx)
                        })),
                );
        }
        rows.when(pages > 1, |rows| {
            let mut pager = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(caption(format!("第 {} / {pages} 页", page + 1)));
            for (name, to) in [
                ("上一页", page.checked_sub(1)),
                ("下一页", (page + 1 < pages).then_some(page + 1)),
            ] {
                pager = pager.child(
                    small(button(name, name, Tone::Secondary, to.is_some())).when_some(
                        to,
                        |el, to| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.page = to;
                                cx.notify();
                            }))
                        },
                    ),
                );
            }
            rows.child(pager)
        })
    }
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choosing = self.form.place == Place::Choosing;
        let title = self.title.read(cx);
        let valid = valid_title(title.text_ref());
        let warning = if title.text_ref().trim().is_empty() {
            "请填写网页标题。"
        } else if title.text_ref().trim().encode_utf16().count() > 512 {
            "标题过长，请缩短后再保存。"
        } else {
            "请移除标题中的控制字符。"
        };
        let can_save = valid && !title.is_composing();
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(18.))
            .gap(px(12.))
            .font_family(theme::UI_FONT)
            .text_size(px(13.))
            .line_height(px(19.))
            .bg(rgb(theme::BACKGROUND))
            .text_color(rgb(theme::TEXT))
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .text_size(px(17.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if choosing {
                        "选择收藏文件夹"
                    } else {
                        "核对网页链接"
                    }),
            );
        let mut footer = div().flex_none().flex().items_center().gap(px(8.));
        if choosing {
            panel = panel.child(self.filter.clone()).child(self.folder_list(cx));
            let loaded = self.form.folders.is_some();
            footer = footer.child(
                button("link-root", "使用根目录", Tone::Secondary, loaded).when(loaded, |el| {
                    el.on_click(cx.listener(|this, _, window, cx| this.select(None, window, cx)))
                }),
            );
        } else {
            let label: SharedString = match self.form.place {
                Place::Folder(i) => self
                    .form
                    .folder(i)
                    .map(|item| format!("文件夹 · {}", item.label).into())
                    .unwrap_or_default(),
                _ => "收藏根目录".into(),
            };
            panel = panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child("网页标题")
                        .when(!valid, |el| {
                            el.child(caption(warning).text_color(rgb(theme::DANGER)))
                        }),
                )
                .child(self.title.clone())
                .child(caption("网址只读，查询参数和页内锚点将一并保存。"))
                .child(
                    div()
                        .id("link-url")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .rounded(px(8.))
                        .bg(rgb(theme::SURFACE))
                        .p(px(12.))
                        .font_family(theme::MONO_FONT)
                        .child(self.url.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(caption("保存到"))
                        .child(
                            div()
                                .id("link-place")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .tooltip(theme::text_tooltip(label.clone()))
                                .child(label),
                        )
                        .child(
                            button("link-browse", "选择文件夹", Tone::Secondary, true).on_click(
                                cx.listener(|this, _, window, cx| this.browse(window, cx)),
                            ),
                        ),
                );
            footer = footer.child(caption("核对窗口保留 5 分钟，点击后写入 EaClip。"));
        }
        panel.child(
            footer
                .child(div().flex_1())
                .child(
                    button("link-cancel", "取消", Tone::Secondary, true)
                        .on_click(cx.listener(|this, _, window, _| this.cancel(window))),
                )
                .when(!choosing, |el| {
                    el.child(
                        button("link-save", "保存链接", Tone::Primary, can_save).when(
                            can_save,
                            |el| {
                                el.on_click(
                                    cx.listener(|this, _, window, cx| this.save(window, cx)),
                                )
                            },
                        ),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests;
