use super::*;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) enum Content {
    Link {
        title: Entity<MessageInput>,
        url: SharedString,
    },
    Files(Vec<SharedString>),
}

// 仅给等宽预览换行。优先在路径段之间断行，长文件名和查询参数按字素拆行。
fn wrapped(value: &str, separators: &[char], columns: usize) -> String {
    let mut text = String::with_capacity(value.len());
    let mut column = 0;
    for segment in value.split_inclusive(separators) {
        let width = segment.width();
        if column > 0 && width <= columns && column + width > columns {
            text.push('\n');
            column = 0;
        }
        for part in segment.graphemes(true) {
            let width = part.width();
            if column + width > columns {
                text.push('\n');
                column = 0;
            }
            text.push_str(part);
            column += width;
        }
    }
    text
}

pub(super) fn preview_url(url: &str) -> String {
    wrapped(url, &['/', '?', '&', '#'], 60)
}

pub(super) fn preview_path(path: &str) -> String {
    wrapped(path, &['\\', '/'], 54)
}

impl Content {
    pub(super) fn new(subject: Subject, cx: &mut Context<Review>) -> Self {
        match subject {
            Subject::Link { title, url } => {
                let title = cx.new(|cx| {
                    let mut input =
                        MessageInput::new(cx).with_character_limit(title.chars().count().max(8192));
                    input.set_placeholder("输入网页标题");
                    input.set_text(title, cx);
                    input
                });
                cx.observe(&title, |_, _, cx| cx.notify()).detach();
                Self::Link {
                    title,
                    url: preview_url(&url).into(),
                }
            }
            Subject::Files(paths) => {
                Self::Files(paths.iter().map(|path| preview_path(path).into()).collect())
            }
        }
    }

    pub(super) fn heading(&self) -> SharedString {
        match self {
            Self::Link { .. } => "核对网页链接".into(),
            Self::Files(paths) => format!("文件和文件夹 · 共 {} 项", paths.len()).into(),
        }
    }

    pub(super) fn confirmation(&self, cx: &App) -> (SharedString, bool) {
        match self {
            Self::Link { title, .. } => {
                let input = title.read(cx);
                (
                    "保存链接".into(),
                    valid_title(input.text_ref()) && !input.is_composing(),
                )
            }
            Self::Files(paths) => (format!("收藏 {} 项", paths.len()).into(), true),
        }
    }

    pub(super) fn preview(&self, panel: Div, cx: &App) -> Div {
        let viewport = div()
            .id("link-url")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .rounded(px(8.))
            .bg(rgb(theme::SURFACE))
            .p(px(12.))
            .font_family(theme::MONO_FONT);
        match self {
            Self::Files(paths) => panel
                .child(caption("仅收藏路径，每项一条，不复制文件，不改写剪贴板。"))
                .child(viewport.flex().flex_col().gap(px(10.)).children(
                    paths.iter().enumerate().map(|(index, path)| {
                        div()
                            .flex_none()
                            .flex()
                            .gap(px(8.))
                            .child(
                                caption(format!("{:02}", index + 1))
                                    .flex_none()
                                    .w(px(22.))
                                    .text_color(rgb(theme::TEXT_MUTED)),
                            )
                            .child(div().flex_1().min_w_0().child(path.clone()))
                    }),
                )),
            Self::Link { title, url } => {
                let text = title.read(cx).text_ref();
                panel
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child("网页标题")
                            .when(!valid_title(text), |el| {
                                let warning = if text.trim().is_empty() {
                                    "请填写网页标题。"
                                } else if text.trim().encode_utf16().count() > 512 {
                                    "标题过长，请缩短后再保存。"
                                } else {
                                    "请移除标题中的控制字符。"
                                };
                                el.child(caption(warning).text_color(rgb(theme::DANGER)))
                            }),
                    )
                    .child(title.clone())
                    .child(caption("网址只读，查询参数和页内锚点将一并保存。"))
                    .child(viewport.child(url.clone()))
            }
        }
    }
}
