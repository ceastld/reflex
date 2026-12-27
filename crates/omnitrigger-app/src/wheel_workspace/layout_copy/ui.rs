use super::*;
use crate::{
    button, caption, card, small,
    theme::{self, rgb},
    Tone,
};
use gpui::{div, prelude::*, px, Div, FontWeight};

fn column() -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(8.))
}

fn heading(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .w_full()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

fn wheel_name(wheels: &Wheels, id: &str, name: &str) -> String {
    if wheels
        .wheels
        .iter()
        .any(|w| w.id != id && w.name.trim() == name.trim())
    {
        format!("“{name}” · {id}")
    } else {
        format!("“{name}”")
    }
}

fn trigger(bindings: &[Binding], id: &str, process: &str) -> String {
    let Some(binding) = application_binding(bindings, id, process) else {
        return "未找到适用的呼出组合，套用不会新增绑定。".into();
    };
    let combo = omnitrigger_windows::format_trigger(&binding.spec);
    if binding.enabled {
        format!("沿用 {combo} · 仍受原触发条件限制")
    } else {
        format!("呼出组合 {combo} 已停用，套用不会启用。")
    }
}

fn external(slots: &[WheelSlot]) -> usize {
    slots
        .iter()
        .filter(|s| matches!(s.action, ActionSpec::External(_)))
        .count()
}

fn summary(slot: &WheelSlot) -> String {
    match &slot.action {
        ActionSpec::Command(_) => "运行程序 / 脚本".into(),
        ActionSpec::External(a) if a.disabled_reason.is_some() => {
            format!("外部动作 · 依赖 {} · 已停用", a.provider)
        }
        action => crate::action_detail(action),
    }
}

fn position(slots: &[WheelSlot], index: usize) -> String {
    let slot = &slots[index];
    let location = match slot.position {
        Some(p) => format!(
            "{} {}/{}{}",
            RING_NAMES[usize::from(p.ring)],
            p.sector + 1,
            p.sectors,
            if p.half_step { " · 偏半格" } else { "" }
        ),
        None => format!("均分 {}/{}", index + 1, slots.len()),
    };
    let scene = slot
        .scene
        .as_ref()
        .map_or_else(String::new, |s| format!(" · 场景 {s}"));
    format!("#{} · {location}{scene}", index + 1)
}

fn change_card(change: diff::Change, before: &[WheelSlot], after: &[WheelSlot]) -> Div {
    let mut panel = column().gap(px(4.));
    match (change.before, change.after) {
        (Some(i), Some(j)) => {
            let (a, b) = (&before[i], &after[j]);
            let label = if a.label == b.label {
                a.label.clone()
            } else {
                format!("{} → {}", a.label, b.label)
            };
            let (from, to) = (position(before, i), position(after, j));
            let location = if from == to {
                from
            } else {
                format!("{from} → {to}")
            };
            let (old, new) = (summary(a), summary(b));
            let description = if a.action == b.action {
                new
            } else if old == new {
                format!("{new} · 动作配置有变化")
            } else {
                format!("{old} → {new}")
            };
            panel = panel
                .child(heading(format!("更改 · {label}")))
                .child(caption(location).w_full())
                .child(caption(description).w_full());
        }
        (before_index, after_index) => {
            let (verb, slots, index) = match (before_index, after_index) {
                (Some(i), None) => ("移除", before, i),
                (None, Some(j)) => ("新增", after, j),
                _ => unreachable!("差异至少涉及一个格子"),
            };
            panel = panel
                .child(heading(format!("{verb} · {}", slots[index].label)))
                .child(caption(position(slots, index)).w_full())
                .child(caption(summary(&slots[index])).w_full());
        }
    }
    card().flex_none().p(px(10.)).child(panel)
}

impl Workspace {
    fn layout_choices(&self, copy: &LayoutCopy, cx: &mut Context<Self>) -> Div {
        let source = &copy.source;
        let mut panel = column()
            .child(heading("选择要覆盖的轮盘"))
            .child(caption("只列出已有同一应用布局且内容不同的轮盘。").w_full());
        for (index, (wheel, app)) in targets(&self.wheels, &source.id, &source.app).enumerate() {
            let id = wheel.id.clone();
            let title = wheel_name(&self.wheels, &id, &wheel.name);
            let label = format!(
                "{} 格 · 其中外部动作 {} 格",
                app.slots.len(),
                external(&app.slots)
            );
            let hint = trigger(self.triggers.bindings(), &id, &app.process);
            let choose = small(button(
                ("layout-target", index),
                "核对变化",
                Tone::Secondary,
                true,
            ))
            .on_click(cx.listener(move |this, _, _, cx| this.choose_layout_target(&id, cx)));
            panel = panel.child(
                card().flex_none().p(px(10.)).child(
                    column()
                        .child(heading(title))
                        .child(caption(label))
                        .child(caption(hint).w_full())
                        .child(choose),
                ),
            );
        }
        panel
    }

    fn layout_pager(&self, review: &Review, row: usize, cx: &mut Context<Self>) -> Div {
        let mut pager = div().flex().items_center().justify_between();
        for (id, label, next, active) in [
            ("layout-prev", "上一页", false, review.page > 0),
            ("layout-next", "下一页", true, !review.last_page()),
        ] {
            if next {
                pager = pager.child(caption(format!("{} / {}", review.page + 1, review.pages())));
            }
            pager = pager.child(
                small(button((id, row), label, Tone::Secondary, active)).when(active, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(review) = this
                            .wheel_layout_copy
                            .as_mut()
                            .and_then(|c| c.review.as_mut())
                        {
                            review.page = if next {
                                (review.page + 1).min(review.pages() - 1)
                            } else {
                                review.page.saturating_sub(1)
                            };
                            this.smooth_scroll.reset(SCROLL_ID);
                            cx.notify();
                        }
                    }))
                }),
            );
        }
        pager
    }

    fn layout_review(&self, source: &Layout, review: &Review, cx: &mut Context<Self>) -> Div {
        let target = &review.target;
        let before = &target.app.slots;
        let after = &source.app.slots;
        let scene_count = |slots: &[WheelSlot]| slots.iter().filter(|s| s.scene.is_some()).count();
        let name = wheel_name(&self.wheels, &target.id, &target.name);
        let added = review.changes.iter().filter(|c| c.before.is_none()).count();
        let removed = review.changes.iter().filter(|c| c.after.is_none()).count();
        let changed = review.changes.len() - added - removed;
        let mut panel = column()
            .child(heading(format!(
                "将覆盖 {name} 的 {} 布局",
                target.app.process
            )))
            .child(caption(trigger(&review.bindings, &target.id, &target.app.process)).w_full())
            .child(
                caption(format!(
                    "共 {} → {} 格 · 场景 {} → {} 格 · 外部 {} → {} 格",
                    before.len(),
                    after.len(),
                    scene_count(before),
                    scene_count(after),
                    external(before),
                    external(after)
                ))
                .w_full(),
            )
            .child(heading(format!(
                "新增 {added} 格 · 更改 {changed} 格 · 移除 {removed} 格"
            )))
            .child(
                caption("以下按目标原布局 → 新布局核对。# 表示配置序号，实际数字键顺序可能变化。")
                    .w_full(),
            );
        if review.pages() > 1 {
            panel = panel.child(self.layout_pager(review, 0, cx));
        }
        let rows = &review.changes[review.page * PAGE_SIZE..];
        for &change in rows.iter().take(PAGE_SIZE) {
            panel = panel.child(change_card(change, before, after));
        }
        if review.pages() > 1 && rows.len() > 3 {
            panel = panel.child(self.layout_pager(review, 1, cx));
        }
        if review.last_page() {
            let enabled = !self.recording && self.wheels_error.is_none();
            let notice = format!(
                "仅覆盖 {name} 的 {} 布局，含场景格。来源、其他布局和绑定不变。不会另建备份轮盘。",
                target.app.process
            );
            panel = panel
                .child(caption(notice).w_full().text_color(rgb(theme::DANGER_TEXT)))
                .child(
                    button("layout-confirm", "确认覆盖布局", Tone::Danger, enabled)
                        .when(enabled, |b| {
                            b.on_click(cx.listener(|this, _, _, cx| this.confirm_layout_copy(cx)))
                        }),
                );
        }
        panel
    }

    pub(crate) fn layout_copy_panel(&self, cx: &mut Context<Self>) -> Div {
        let Some(copy) = &self.wheel_layout_copy else {
            return div();
        };
        let source = &copy.source;
        let multiple = targets(&self.wheels, &source.id, &source.app)
            .nth(1)
            .is_some();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("套用应用布局"),
            )
            .when(copy.review.is_some() && multiple, |header| {
                header.child(
                    small(button("layout-reselect", "改选目标", Tone::Ghost, true)).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(copy) = &mut this.wheel_layout_copy {
                                copy.review = None;
                                this.smooth_scroll.reset(SCROLL_ID);
                                this.error = None;
                                cx.notify();
                            }
                        }),
                    ),
                )
            })
            .child(
                small(button("layout-cancel", "取消", Tone::Ghost, true)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.wheel_layout_copy = None;
                        this.error = None;
                        cx.notify();
                    },
                )),
            );
        let label = wheel_name(&self.wheels, &source.id, &source.name);
        column()
            .gap(px(12.))
            .child(header)
            .child(caption(format!("来源 · {label} · {}", source.app.process)).w_full())
            .child(match &copy.review {
                Some(review) => self.layout_review(source, review, cx),
                None => self.layout_choices(copy, cx),
            })
    }
}
