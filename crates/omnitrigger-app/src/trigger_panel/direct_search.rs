//! 精确匹配选中页眉按钮，保留普通卡片的顺序和 1–9 编号。
use super::*;
use crate::{
    eaclip::Verb,
    settings::{ActionSpec, Binding},
};

impl PanelItem {
    /// 标题与直连词对应，且已核实启动器。不能据此推断旧动作实际做了什么。
    pub(super) fn legacy_alias(&self) -> Option<Verb> {
        if !crate::legacy_wheel::calls_quicker(&self.binding.action) {
            return None;
        }
        Verb::exact_query(&self.title)
    }

    // 多参数等形式不足以认定具体旧动作；同名精确查询也不能自动运行启动器。
    fn guarded_alias(&self, query: &str) -> Option<Verb> {
        if let Some(verb) = self.legacy_alias() {
            return Some(verb);
        }
        if !crate::legacy_wheel::opens_quicker(&self.binding.action) {
            return None;
        }
        let verb = Verb::exact_query(query)?;
        (Verb::exact_query(&self.title) == Some(verb)).then_some(verb)
    }

    /// items 已按呼出时的应用和指针窗口匹配。不能再按分组、筛选词或就绪状态缩小范围。
    pub(super) fn requires_choice(&self, items: &[Self], query: &str) -> bool {
        self.guarded_alias(query).is_some()
            || (crate::legacy_wheel::opens_quicker(&self.binding.action)
                && items
                    .iter()
                    .any(|direct| crate::service::shadows_quicker(&direct.binding, &self.binding)))
    }

    pub(super) fn source_label(&self, direct: Option<PanelDirect>) -> Option<&'static str> {
        // 有人会把旧卡改名，或让它排在后面。显示启动器不应取决于当前查询或卡片排序。
        crate::legacy_wheel::source_label(&self.binding.action)
            .filter(|label| direct.is_some() || *label == "Quicker")
    }

    pub(super) fn source_hint(&self, label: &str) -> String {
        let verb = match self.state {
            PanelState::Ready => "点击运行",
            PanelState::Running => "执行中",
            PanelState::Disabled => "已停用",
            PanelState::Unavailable => "未就绪",
        };
        let mut hint = format!("{verb} {label}");
        let name = match &self.binding.action {
            ActionSpec::External(action)
                if label != "Quicker"
                    && !action.provider.trim().eq_ignore_ascii_case("Quicker") =>
            {
                action.provider.trim()
            }
            ActionSpec::Invoke(call) => call.package_id.as_str(),
            _ => "",
        };
        if !name.is_empty()
            && !name.contains(['/', '\\', ':'])
            && !name.chars().any(char::is_control)
        {
            hint.push_str(" · ");
            hint.push_str(name);
        }
        hint
    }
}

pub(super) fn source_badge(label: &'static str) -> Div {
    div()
        .flex_none()
        .h(px(30.))
        .px(px(6.))
        .rounded(px(7.))
        .bg(rgb(theme::RECORD_CAP))
        .border_1()
        .border_color(rgb(theme::RECORD_LINE))
        .flex()
        .items_center()
        .text_color(rgb(theme::RECORD_TEXT))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label)
}

impl PanelDirect {
    // 顶部直连和工具页用同一批动作。这里的顺序也是工具页原九项之后的顺序。
    pub(crate) const MENUS: [Self; 7] = [
        Self::FileMenu,
        Self::Clipboard,
        Self::ClipShow,
        Self::ClipboardMenu,
        Self::SearchClipboard,
        Self::WindowMenu,
        Self::TextMenu,
    ];

    fn from_verb(verb: Verb) -> Option<Self> {
        Self::MENUS.into_iter().find(|action| action.verb() == verb)
    }

    pub(super) fn alias(self) -> &'static str {
        match self {
            Self::FileMenu => "wjcd",
            Self::WindowMenu => "ckcd",
            Self::TextMenu => "wbcd",
            Self::Clipboard => "jtb",
            Self::ClipShow => "dkjtb",
            Self::ClipboardMenu => "jtbcd",
            Self::SearchClipboard => "ssjtb",
            Self::Tool(tool) => tool.alias(),
        }
    }
}

impl PanelContext {
    // 分组只筛选下方的卡片。切换分组不能让回车从页眉跳到同名的旧调用。
    pub(super) fn exact(&self, query: &str) -> Option<PanelDirect> {
        if !self.direct_queries {
            return None;
        }
        Verb::exact_query(query).and_then(PanelDirect::from_verb)
    }

    pub(super) fn direct_request(&self, action: PanelDirect) -> Option<PanelRequest> {
        (self.direct_queries && self.direct_ready(self.generation))
            .then(|| PanelRequest::Direct(action, self.target.clone(), self.generation))
    }

    fn direct_warning(&self) -> Option<&'static str> {
        match self.direct {
            Some(buttons) if buttons.generation == self.generation && buttons.busy => {
                Some("EaClip 正忙，请稍后再按回车")
            }
            _ if self.direct_ready(self.generation) => None,
            _ => Some("无法直连，请检查 EaClip 和原窗口"),
        }
    }
}

impl TriggerPanel {
    /// 专属动作挡住的程序即使没有标准动作编号，手动选中时也要能看见它的去向。
    pub(super) fn card_source(
        &self,
        item: &PanelItem,
        direct: Option<PanelDirect>,
    ) -> Option<&'static str> {
        if item.requires_choice(&self.items, &self.query) {
            Some("Quicker")
        } else {
            item.source_label(direct)
        }
    }

    pub(super) fn manual_choice(&self) -> Option<&PanelItem> {
        if self.tools_open
            || self.selected.is_some()
            || self.query.trim().is_empty()
            || self.exact_direct().is_some()
        {
            return None;
        }
        let first = first_ready(&self.items, &self.visible_items)?;
        let item = &self.items[self.visible_items[first]];
        item.requires_choice(&self.items, &self.query)
            .then_some(item)
    }

    pub(super) fn manual_footer(&self, base: Div, item: &PanelItem) -> Div {
        let message = match item.guarded_alias(&self.query) {
            Some(verb) if self.context.direct_queries => match PanelDirect::from_verb(verb) {
                Some(action) => format!(
                    "旧卡会调用 Quicker，输入 {} 可查找 EaClip 直连",
                    action.alias()
                ),
                None if self.tools_available()
                    && PanelDirect::tool_for(&self.query).is_some_and(|a| a.verb() == verb) =>
                {
                    "旧卡会调用 Quicker，点「EaClip」可直接选中同名工具".to_owned()
                }
                None => format!(
                    "旧卡会调用 Quicker，在快搜输入 ea:{} 可查找直连",
                    verb.wheel_label()
                ),
            },
            Some(_) => "旧卡会调用 Quicker，请明确选择要运行的卡片".to_owned(),
            None => "同一输入有 EaClip 专属绑定，旧卡会调用 Quicker".to_owned(),
        };
        base.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(theme::RECORD_TEXT))
                .child(message),
        )
        .child(hint_key("↓"))
        .child("选卡片")
        .child(hint_key("Esc"))
        .child("清除筛选")
    }

    pub(super) fn exact_direct(&self) -> Option<PanelDirect> {
        if self.tools_open {
            return None;
        }
        self.context.exact(&self.query)
    }

    pub(super) fn chosen_direct(&self) -> Option<PanelDirect> {
        if self.selection_lost || self.selected.is_some() {
            return None;
        }
        self.exact_direct()
    }

    pub(super) fn ready_binding(&self, id: u64) -> Option<&Binding> {
        if self.tools_open {
            return None;
        }
        self.visible_items
            .iter()
            .map(|&i| &self.items[i])
            .find(|item| item.id == id && item.state == PanelState::Ready)
            .map(|item| &item.binding)
    }

    pub(super) fn press_tile(&mut self, id: u64, generation: u64) {
        self.tile_press = if self.visible && !self.closing && generation == self.context.generation
        {
            self.ready_binding(id).cloned().map(Box::new)
        } else {
            None
        };
    }

    pub(super) fn take_tile(&mut self, id: u64, generation: u64) -> Option<PanelRequest> {
        let pressed = self.tile_press.take()?;
        if generation != self.context.generation || self.ready_binding(id)? != pressed.as_ref() {
            return None;
        }
        Some(PanelRequest::Run(
            pressed,
            self.context.target.clone(),
            generation,
        ))
    }

    pub(super) fn direct_footer(
        &self,
        base: Div,
        action: PanelDirect,
        window_hovered: bool,
    ) -> Div {
        let left = div().flex_1().min_w_0().flex().items_center().gap(px(6.));
        let left = match self.context.direct_warning() {
            Some(reason) => left.text_color(rgb(theme::RECORD_TEXT)).child(reason),
            None => left
                .text_color(rgb(theme::ACCENT))
                .child(hint_icon(Icon::Enter))
                .child(format!("EaClip · {}", action.label())),
        };
        let hovered = self.active_item(window_hovered).and_then(|item| {
            self.card_source(item, Some(action))
                .map(|label| item.source_hint(label))
        });
        base.child(left.when_some(hovered, |el, hint| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .ml(px(6.))
                    .text_color(rgb(theme::RECORD_TEXT))
                    .child(hint),
            )
        }))
        .when(!self.visible_items.is_empty(), |el| {
            el.child(hint_key("↓")).child("选卡片")
        })
        .child(hint_key("Esc"))
        .child("清除筛选")
    }

    // 直连并不要求有同名绑定，只有直连结果时避免显示“没有匹配的动作”。
    pub(super) fn direct_result(&self, action: PanelDirect) -> Div {
        let glyph = match action {
            PanelDirect::Clipboard | PanelDirect::ClipShow | PanelDirect::ClipboardMenu => {
                Icon::Clipboard
            }
            PanelDirect::SearchClipboard => Icon::Search,
            PanelDirect::FileMenu
            | PanelDirect::WindowMenu
            | PanelDirect::TextMenu
            | PanelDirect::Tool(_) => Icon::Grid,
        };
        div()
            .flex_1()
            .min_h_0()
            .px(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(glyph, 18., theme::ACCENT))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(format!("EaClip · {}", action.label())),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(action.hint()),
            )
    }
}
