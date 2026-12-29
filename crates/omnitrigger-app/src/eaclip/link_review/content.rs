use super::*;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) enum Content {
    Link {
        title: Entity<MessageInput>,
        url: SharedString,
    },
    TypedLink(TypedLink),
    Files(Vec<SharedString>),
}

pub(super) struct TypedLink {
    pub(super) url: Entity<MessageInput>,
    pub(super) title: Entity<MessageInput>,
}

impl TypedLink {
    fn new(cx: &mut Context<Review>) -> Self {
        let mut field = |limit, placeholder: &'static str| {
            let field = cx.new(|cx| {
                let mut input = MessageInput::new(cx).with_exact_text(limit);
                input.set_placeholder(placeholder);
                input
            });
            cx.observe(&field, |_, _, cx| cx.notify()).detach();
            field
        };
        Self {
            url: field(8192, "https://example.com/"),
            title: field(512, "留空使用域名"),
        }
    }

    fn address<'a>(&'a self, cx: &'a App) -> Result<(&'a str, String), &'static str> {
        let input = self.url.read(cx);
        if input.edit_rejected() {
            return Err("网址过长，本次输入未采用，请缩短后重新填写。");
        }
        if input.is_composing() {
            return Err("请先完成网址输入。");
        }
        let url = input.text_ref();
        let domain =
            typed_title(url).ok_or("请填写单个完整的 HTTP 或 HTTPS 网址，不含空白或换行。")?;
        Ok((url, domain))
    }

    fn title<'a>(&'a self, cx: &'a App) -> Result<&'a str, &'static str> {
        let input = self.title.read(cx);
        if input.edit_rejected() {
            return Err("标题过长，本次输入未采用，请缩短后重新填写。");
        }
        if input.is_composing() {
            return Err("请先完成标题输入。");
        }
        let title = input.text_ref();
        if !title.is_empty() && !valid_title(title) {
            if title.trim().is_empty() {
                return Err("标题不能只有空白，清空后可使用域名。");
            }
            return Err("请移除控制字符或清空标题。");
        }
        Ok(title.trim())
    }

    pub(super) fn checked<'a>(&'a self, cx: &'a App) -> Option<(&'a str, String)> {
        let (url, domain) = self.address(cx).ok()?;
        let title = self.title(cx).ok()?;
        Some((
            url,
            if title.is_empty() {
                domain
            } else {
                title.to_owned()
            },
        ))
    }

    fn preview(&self, panel: Div, viewport: gpui::Stateful<Div>, cx: &App) -> Div {
        let address = self.address(cx);
        let url = self.url.read(cx);
        let heading = |label: &'static str, help: Result<&'static str, &'static str>| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(label)
                .child(match help {
                    Ok(hint) => caption(hint),
                    Err(warning) => caption(warning).text_color(rgb(theme::DANGER)),
                })
        };
        let title = self.title(cx);
        let (hint, preview) = match address {
            Ok((address, domain)) => {
                let mut details = div().flex().flex_col().gap(px(6.));
                if let Ok(text) = title {
                    let final_title = if text.is_empty() {
                        domain.as_str()
                    } else {
                        text
                    };
                    details =
                        details.child(div().font_weight(FontWeight::SEMIBOLD).child(wrapped(
                            final_title,
                            &[' '],
                            54,
                        )));
                }
                (
                    Ok("将保留查询参数和页内锚点。"),
                    details.child(
                        div()
                            .text_color(rgb(theme::TEXT_SOFT))
                            .child(preview_url(address)),
                    ),
                )
            }
            Err(_) if url.text_ref().is_empty() && !url.edit_rejected() => (
                Ok("请输入完整的 HTTP 或 HTTPS 网址。"),
                div().child(caption(
                    "输入后可核对标题和完整网址。不会自动读取剪贴板或网页。",
                )),
            ),
            Err(warning) => (Err(warning), div().child(caption("请先检查网址。"))),
        };
        panel
            .child(heading("网址", hint))
            .child(self.url.clone())
            .child(heading("标题", title.map(|_| "选填，留空使用域名。")))
            .child(self.title.clone())
            .child(caption("收藏预览"))
            .child(viewport.child(preview))
    }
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
            Subject::TypedLink => Self::TypedLink(TypedLink::new(cx)),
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
            Self::TypedLink(_) => "手动收藏网址".into(),
            Self::Link { .. } => "核对网页链接".into(),
            Self::Files(paths) => format!("文件和文件夹 · 共 {} 项", paths.len()).into(),
        }
    }

    pub(super) fn confirmation(&self, cx: &App) -> (SharedString, bool) {
        match self {
            Self::TypedLink(fields) => ("保存链接".into(), fields.checked(cx).is_some()),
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
            Self::TypedLink(fields) => fields.preview(panel, viewport, cx),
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
