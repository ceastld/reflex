//! GPUI 只渲染当前帧并回传控件编号，脚本状态和回调留在动作端。
use super::{Kind, Node, Panel, Tone};
use crate::{assets::Icon, theme};
use gpui::{
    div, prelude::*, px, relative, AlignSelf, AnyElement, Context, Div, FontWeight, KeyDownEvent,
    ScrollHandle, Window,
};

fn color(tone: Option<Tone>, default: u32) -> u32 {
    match tone.unwrap_or(Tone::Default) {
        Tone::Default => default,
        Tone::Muted => theme::TEXT_MUTED,
        Tone::Accent => theme::ACCENT,
        Tone::Success => theme::ACCENT_2,
        Tone::Warning => theme::RECORD,
        Tone::Danger => theme::DANGER,
    }
}

fn checkbox(checked: bool) -> Div {
    div()
        .size(px(17.))
        .flex_none()
        .rounded(px(5.))
        .border_1()
        .border_color(theme::rgb(if checked {
            theme::ACCENT
        } else {
            theme::BORDER_HI
        }))
        .when(checked, |el| {
            el.bg(theme::rgb(theme::ACCENT))
                .flex()
                .items_center()
                .justify_center()
                .child(theme::icon(Icon::Check, 14., theme::ON_ACCENT))
        })
}

fn component(node: &Node, in_column: bool) -> Div {
    use Kind::*;
    let gap = |fallback| px(node.gap.unwrap_or(fallback) as f32);
    let mut el = div().min_w_0().max_w(relative(1.)).flex();
    if in_column {
        el = el.flex_shrink_0();
        if matches!(node.kind, Button | Link | Pill) {
            el.style().align_self = Some(AlignSelf::FlexStart);
        }
    }
    let fg = color(node.tone, theme::TEXT);
    match node.kind {
        Stack => el.flex_col().gap(gap(12)),
        Row => el.flex_wrap().items_center().gap(gap(8)),
        Card => el
            .flex_col()
            .gap(gap(12))
            .p(px(18.))
            .rounded(px(12.))
            .bg(theme::rgb(theme::ROW))
            .border_1()
            .border_color(theme::rgb(theme::BORDER)),
        CardHeader => el
            .flex_col()
            .gap(gap(6))
            .pb(px(12.))
            .border_b_1()
            .border_color(theme::rgb(theme::BORDER))
            .font_weight(FontWeight::SEMIBOLD),
        CardBody => el.flex_col().gap(gap(10)),
        Divider => el.w_full().h(px(1.)).bg(theme::rgb(theme::BORDER)),
        H1 | H2 | H3 => {
            let size = match node.kind {
                H1 => 24.,
                H2 => 19.,
                _ => 16.,
            };
            el.flex_wrap()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(size))
                .line_height(px(size + 10.))
                .text_color(theme::rgb(fg))
        }
        Text => el
            .flex_wrap()
            .text_color(theme::rgb(color(node.tone, theme::TEXT_SOFT))),
        Literal => el.child(node.text.clone()),
        Code => el
            .flex_wrap()
            .p(px(10.))
            .rounded(px(7.))
            .bg(theme::rgb(theme::SURFACE))
            .font_family(theme::MONO_FONT)
            .text_size(px(13.))
            .text_color(theme::rgb(fg)),
        Pill => {
            let tint = color(node.tone, theme::ACCENT);
            el.flex_wrap()
                .px(px(9.))
                .py(px(2.))
                .rounded(px(11.))
                .bg(theme::hsla(tint, 0.12))
                .text_color(theme::rgb(tint))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(12.))
                .line_height(px(18.))
        }
        Link => el
            .flex_wrap()
            .text_color(theme::rgb(color(node.tone, theme::ACCENT))),
        Button => el
            .flex_wrap()
            .items_center()
            .justify_center()
            .px(px(14.))
            .py(px(5.))
            .rounded(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(theme::rgb(color(node.tone, theme::ACCENT)))
            .text_color(theme::rgb(theme::ON_ACCENT)),
        Checkbox => el
            .items_center()
            .gap(px(9.))
            .py(px(3.))
            .px(px(4.))
            .rounded(px(6.))
            .text_color(theme::rgb(fg))
            .child(checkbox(node.checked)),
    }
}

// Tab 可能跳到卡片内的任意层。只在切换焦点后滚动一次，滚轮浏览时不吸回焦点。
fn reveal(el: Div, scroll: ScrollHandle) -> Div {
    el.on_children_prepainted(move |bounds, window, _| {
        let Some(item) = bounds.into_iter().reduce(|a, b| a.union(&b)) else {
            return;
        };
        let viewport = scroll.bounds();
        let above = viewport.top() + px(14.) - item.top();
        let below = viewport.bottom() - px(14.) - item.bottom();
        if above > px(0.) || below < px(0.) {
            let mut offset = scroll.offset();
            offset.y += if above > px(0.) { above } else { below };
            scroll.set_offset(offset);
            window.request_animation_frame();
        }
    })
}

impl Panel {
    fn element(&self, node: &Node, in_column: bool, cx: &Context<Self>) -> AnyElement {
        let column = matches!(
            node.kind,
            Kind::Stack | Kind::Card | Kind::CardHeader | Kind::CardBody
        );
        let el = component(node, in_column).children(
            node.children
                .iter()
                .map(|child| self.element(child, column, cx)),
        );
        // 禁用或重新启用时保留焦点框的位置，避免其下控件跳动。
        let el = el.when(
            matches!(node.kind, Kind::Button | Kind::Checkbox | Kind::Link),
            |el| el.border_1().border_color(theme::hsla(theme::TEXT, 0.)),
        );
        let Some(id) = node.id.filter(|_| !node.disabled) else {
            return el
                .when(node.disabled, |el| el.opacity(0.5))
                .into_any_element();
        };
        let selected = self.selected == Some(id);
        let kind = node.kind;
        let tint = color(node.tone, theme::ACCENT);
        el.when(selected, |el| {
            el.border_color(theme::hsla(theme::TEXT, 0.9))
        })
        .when(selected && self.reveal_selection, |el| {
            reveal(el, self.scroll.clone())
        })
        .id(("script-panel-control", id as usize))
        .when_some(node.href.clone(), |el, url| {
            el.tooltip(theme::text_tooltip(url.into()))
        })
        .when(!self.pending, |el| {
            el.cursor_pointer()
                .hover(move |style| match kind {
                    Kind::Link => style.underline(),
                    Kind::Button => style.bg(theme::hover_fill(tint)),
                    _ => style.bg(theme::rgb(theme::SURFACE_HI)),
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if !this.pending {
                        this.selected = Some(id);
                        this.activate(id, window, cx);
                    }
                }))
        })
        .into_any_element()
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = &event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.dismiss(window),
            "tab" if !self.pending => {
                self.selected = next_control(&self.root, self.selected, modifiers.shift);
                self.reveal_selection = true;
                cx.notify();
            }
            "enter" | "space" if !self.pending && !event.is_held => {
                if let Some(id) = self.selected {
                    self.activate(id, window, cx);
                }
            }
            "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                let mut offset = self.scroll.offset();
                let page = self.scroll.bounds().size.height;
                offset.y = match event.keystroke.key.as_str() {
                    "up" => offset.y + px(36.),
                    "down" => offset.y - px(36.),
                    "pageup" => offset.y + page,
                    "pagedown" => offset.y - page,
                    "home" => px(0.),
                    _ => -self.scroll.max_offset().height,
                };
                self.scroll.set_offset(offset);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

fn next_control(root: &Node, selected: Option<u32>, reverse: bool) -> Option<u32> {
    fn collect(node: &Node, ids: &mut Vec<u32>) {
        if !node.disabled {
            ids.extend(node.id);
            for child in &node.children {
                collect(child, ids);
            }
        }
    }
    let mut ids = Vec::new();
    collect(root, &mut ids);
    if reverse {
        ids.reverse();
    }
    ids.iter()
        .position(|id| Some(*id) == selected)
        .and_then(|index| ids.get(index + 1))
        .or_else(|| ids.first())
        .copied()
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.element(&self.root, true, cx);
        self.reveal_selection = false;
        div()
            .id("script-panel")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .bg(theme::rgb(theme::BACKGROUND))
            .font_family(theme::UI_FONT)
            .text_size(px(14.))
            .line_height(px(23.))
            .text_color(theme::rgb(theme::TEXT))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().w_full().flex().flex_col().p(px(24.)).child(content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tab_follows_nested_controls_skips_disabled_and_wraps() {
        let root: Node = serde_json::from_value(json!({
            "kind":"Stack", "children":[
                {"kind":"Checkbox", "id":7},
                {"kind":"Card", "children":[
                    {"kind":"Button", "disabled":true},
                    {"kind":"Link", "href":"https://example.com", "id":3}
                ]},
                {"kind":"Button", "id":5}
            ]
        }))
        .unwrap();
        assert_eq!(next_control(&root, None, false), Some(7));
        assert_eq!(next_control(&root, Some(7), false), Some(3));
        assert_eq!(next_control(&root, Some(3), true), Some(7));
        assert_eq!(next_control(&root, Some(5), false), Some(7));
        assert_eq!(next_control(&root, Some(7), true), Some(5));
        assert_eq!(next_control(&root, Some(99), true), Some(5));
        assert_eq!(
            next_control(&root.children[1].children[0], None, false),
            None
        );
    }
}
