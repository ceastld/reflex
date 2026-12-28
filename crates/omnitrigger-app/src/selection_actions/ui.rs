use super::{SearchSite, SelectionAction, DEFAULT_SEARCH};
use crate::{
    button, caption, card, icon_tile, theme, ActionSpec, Icon, MessageInput, Tone, Workspace,
};
use gpui::{div, prelude::*, px, App, Context, Div, Entity, FontWeight};

pub(crate) fn url_input(action: &ActionSpec, cx: &mut Context<Workspace>) -> Entity<MessageInput> {
    let input = cx.new(|cx| {
        // 留出超限空间，让验证器报告错误，避免粘贴时静默截成一个仍然有效的地址。
        let mut input = MessageInput::new(cx).with_character_limit(8192);
        input.set_placeholder(DEFAULT_SEARCH);
        let url = match action {
            ActionSpec::Selection(action) => action.search_url().unwrap_or(DEFAULT_SEARCH),
            _ => DEFAULT_SEARCH,
        };
        input.set_text(url.to_owned(), cx);
        input
    });
    cx.observe(&input, |_, _, cx| cx.notify()).detach();
    input
}

impl Workspace {
    pub(crate) fn search_site_tabs(
        id: &'static str,
        current: Option<SearchSite>,
        cx: &mut Context<Self>,
        select: impl Fn(&mut Self, SearchSite, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        let mut bar = theme::segments().w_full();
        for (index, site) in SearchSite::ALL.into_iter().enumerate() {
            let active = current == Some(site);
            let select = select.clone();
            bar = bar.child(
                theme::segment((id, index), site.host(), active)
                    .flex_1()
                    .when(!active, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            if !this.recording {
                                select(this, site, cx);
                            }
                        }))
                    }),
            );
        }
        bar
    }

    pub(crate) fn selection_draft(
        &self,
        action: &SelectionAction,
        cx: &App,
    ) -> Result<SelectionAction, String> {
        let draft = action
            .with_search_url(self.selection_url.read(cx).text())
            .unwrap_or_else(|| action.clone());
        draft.validate()?;
        Ok(draft)
    }

    pub(crate) fn selection_fields(&self, action: &SelectionAction, cx: &mut Context<Self>) -> Div {
        let mut options = theme::segments();
        for (id, candidate) in [
            ("selection-search", SelectionAction::search()),
            (
                "selection-prefix",
                SelectionAction::SearchPrefixOrOpenFile {
                    url: DEFAULT_SEARCH.into(),
                },
            ),
            ("selection-open", SelectionAction::OpenLinks {}),
        ] {
            let current = candidate.label() == action.label();
            options = options.child(
                theme::segment(id, candidate.label(), current)
                    .flex_1()
                    .when(!current && !self.recording, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            let ActionSpec::Selection(previous) = &this.draft_action else {
                                return;
                            };
                            let name = this.message.read(cx).text();
                            if name.trim().is_empty() || name == previous.label() {
                                this.message
                                    .update(cx, |input, cx| input.set_text(candidate.label(), cx));
                            }
                            // 来回切换时保留尚未保存的搜索地址。
                            this.draft_action = ActionSpec::Selection(candidate.clone());
                            cx.notify();
                        }))
                    }),
            );
        }
        let body = div().flex().flex_col().gap(px(8.)).child(options);
        let body = match action {
            SelectionAction::SearchOrOpenFile { .. }
            | SelectionAction::SearchPrefixOrOpenFile { .. } => body.child(Self::input_field(
                "搜索网址",
                &self.selection_url,
                Some("在路径或查询中用 %s 表示搜索词。"),
            )),
            SelectionAction::OpenLinks {} => body,
        };
        let hint = match self.selection_draft(action, cx) {
            Ok(draft) => draft.description(),
            Err(error) => error,
        };
        body.child(caption(hint)).child(caption(
            "保存后在原窗口触发。使用系统选区读取，不会复制或读取剪贴板。",
        ))
    }

    pub(crate) fn selection_catalog(&self, query: &str, cx: &mut Context<Self>) -> Option<Div> {
        let mut cards = div().flex().flex_col().gap(px(10.));
        let mut found = false;
        for (id, action) in [
            ("choose-selection-search", SelectionAction::search()),
            ("choose-selection-links", SelectionAction::OpenLinks {}),
        ] {
            if !action.keywords().to_lowercase().contains(query) {
                continue;
            }
            found = true;
            cards = cards.child(
                card()
                    .p(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(icon_tile(Icon::Search, theme::ACCENT, 40.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(action.label()),
                            )
                            .child(caption(action.description())),
                    )
                    .child(button(id, "设置触发", Tone::Primary, !self.recording).when(
                        !self.recording,
                        |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                if this.begin_builtin_draft(cx) {
                                    this.message
                                        .update(cx, |input, cx| input.set_text(action.label(), cx));
                                    this.load_action(ActionSpec::Selection(action.clone()), cx);
                                    this.finish_builtin_draft("选区操作", cx);
                                }
                            }))
                        },
                    )),
            );
        }
        found.then_some(cards)
    }
}
