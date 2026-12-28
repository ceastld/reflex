//! 精确匹配选中页眉按钮，保留普通卡片的顺序和 1–9 编号。
use super::*;
use crate::{eaclip::Verb, settings::Binding};

impl PanelContext {
    pub(super) fn exact(&self, group: Group, query: &str) -> Option<PanelDirect> {
        if !self.direct_queries || group != Group::All {
            return None;
        }
        match Verb::panel_query(query)? {
            Verb::FileMenu => Some(PanelDirect::FileMenu),
            Verb::ClipToggle => Some(PanelDirect::Clipboard),
            _ => None,
        }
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
    pub(super) fn exact_direct(&self) -> Option<PanelDirect> {
        self.context.exact(self.group, &self.query)
    }

    pub(super) fn chosen_direct(&self) -> Option<PanelDirect> {
        if self.selection_lost || self.selected.is_some() {
            return None;
        }
        self.exact_direct()
    }

    pub(super) fn ready_binding(&self, id: u64) -> Option<&Binding> {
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

    pub(super) fn direct_footer(&self, base: Div, action: PanelDirect) -> Div {
        let left = div().flex_1().min_w_0().flex().items_center().gap(px(6.));
        let left = match self.context.direct_warning() {
            Some(reason) => left.text_color(rgb(theme::RECORD_TEXT)).child(reason),
            None => left
                .text_color(rgb(theme::ACCENT))
                .child(hint_icon(Icon::Enter))
                .child(format!("EaClip · {}", action.label())),
        };
        base.child(left)
            .when(!self.visible_items.is_empty(), |el| {
                el.child(hint_key("↓")).child("选卡片")
            })
            .child(hint_key("Esc"))
            .child("清除筛选")
    }

    // 直连并不要求有同名绑定，只有直连结果时避免显示“没有匹配的动作”。
    pub(super) fn direct_result(&self, action: PanelDirect) -> Div {
        let glyph = match action {
            PanelDirect::Clipboard => Icon::Clipboard,
            PanelDirect::FileMenu => Icon::Grid,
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
