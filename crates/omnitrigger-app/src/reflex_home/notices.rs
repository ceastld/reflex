//! 只整理已启用的纯提示。勾选留在本页，确认保存时才改变监听。
use super::*;

#[cfg(test)]
mod tests;

fn eligible(item: &Binding) -> bool {
    item.enabled && matches!(item.action, ActionSpec::Notification)
}

fn example(item: &Binding, defaults: &[Binding]) -> bool {
    let Some(template) = defaults
        .iter()
        .find(|d| d.spec.id == item.spec.id && eligible(d))
    else {
        return false;
    };
    let mut expected = template.clone();
    // 早期版本的同一条出厂提示只改过产品名。其余字段及自定义文字都不放宽。
    if item.spec.id == 1
        && matches!(
            item.message.as_str(),
            "CapsLock + W 已触发，OmniTrig 工作正常。"
                | "CapsLock + W 已触发，OmniTrigger 工作正常。"
        )
    {
        expected.message.clone_from(&item.message);
    }
    settings::same_bindings(std::slice::from_ref(item), &[expected])
}

pub(super) struct Review {
    base: String,
    rows: Vec<Binding>,
    examples: HashSet<u64>,
    picked: HashSet<u64>,
}

impl Review {
    fn new(config: &std::path::Path, live: &[Binding]) -> Result<Self, String> {
        if reflex::has_pending(config)? {
            return Err("已有待确认方案，请刷新后先处理。".into());
        }
        let rows: Vec<_> = live.iter().filter(|b| eligible(b)).cloned().collect();
        let first = rows.first().ok_or("没有已启用的提示组合。")?;
        let (_, base) = reflex::for_edit(config, first.spec.id, live)?;
        let defaults = settings::defaults();
        let examples: HashSet<_> = rows
            .iter()
            .filter(|b| example(b, &defaults))
            .map(|b| b.spec.id)
            .collect();
        Ok(Self {
            base,
            rows,
            picked: examples.clone(),
            examples,
        })
    }

    fn toggle(&mut self, id: u64) {
        if !self.picked.remove(&id) && self.rows.iter().any(|b| b.spec.id == id) {
            self.picked.insert(id);
        }
    }

    fn request(&self, live: &[Binding]) -> Result<Request, String> {
        if !(1..=32).contains(&self.picked.len()) {
            return Err("请勾选 1 至 32 条准备停用的提示。".into());
        }
        if !live.iter().filter(|b| eligible(b)).eq(self.rows.iter()) {
            return Err("提示组合已变化，请刷新后重新核对。".into());
        }
        let changes = self
            .rows
            .iter()
            .filter(|b| self.picked.contains(&b.spec.id))
            .map(|b| {
                let mut disabled = b.clone();
                disabled.enabled = false;
                reflex::binding_value(&disabled)
            })
            .collect();
        Ok(Request {
            title: format!("停用 {} 条提示组合", self.picked.len()),
            base: Some(self.base.clone()),
            changes,
        })
    }
}

impl Workspace {
    pub(super) fn notice_entry(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        if !self.home_idle() || self.home_changes_pending() || self.home.practice.is_some() {
            return None;
        }
        let count = self
            .triggers
            .bindings()
            .iter()
            .filter(|b| eligible(b))
            .count();
        (count > 0).then(|| {
            small(button(
                "home-review-notices",
                format!("整理提示 · {count}"),
                Tone::Ghost,
                true,
            ))
            .on_click(cx.listener(|this, _, _, cx| this.open_notices(cx)))
        })
    }

    pub(super) fn open_notices(&mut self, cx: &mut Context<Self>) {
        if !self.home_idle() || self.home_changes_pending() || self.home.practice.is_some() {
            return;
        }
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        match Review::new(&settings::path(), self.triggers.bindings()) {
            Ok(review) => {
                self.home.notice_review = Some(review);
                self.home.notice = None;
            }
            Err(reason) => self.home.notice = Some(reason),
        }
        cx.notify();
    }

    pub(super) fn stage_notices(&mut self, cx: &mut Context<Self>) {
        let Some(review) = &self.home.notice_review else {
            return;
        };
        if self.page != Page::Home || self.recording || self.home.draft.is_some() {
            return;
        }
        match review.request(self.triggers.bindings()) {
            Ok(request) => self.stage_home(request, cx),
            Err(reason) => {
                self.home.notice = Some(reason);
                cx.notify();
            }
        }
    }

    pub(super) fn notice_choices(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let count = review.picked.len();
        let ready = (1..=32).contains(&count);
        let mut card = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .border_1()
            .border_color(rgb(theme::DIVIDER))
            .rounded(px(12.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("整理仅显示提示的组合"),
            )
            .child(detail_line(
                "勾选要停用的组合。只预选未改动的内置示例。停用会保留配置，可在触发器中重新启用。",
                theme::TEXT_SOFT,
            ));
        for row in &review.rows {
            let id = row.spec.id;
            let picked = review.picked.contains(&id);
            let color = if picked {
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            };
            let scope = binding_context_label(row).unwrap_or_else(|| "所有应用".into());
            let kind = if review.examples.contains(&id) {
                "内置示例"
            } else {
                "自定义"
            };
            card = card.child(
                div()
                    .id(("notice-pick", id))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(rgb(theme::DIVIDER))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::SURFACE_HI)))
                    .child(
                        div()
                            .flex_none()
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(color))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(picked, |mark| {
                                mark.bg(rgb(color))
                                    .child(icon(Icon::Check, 13., theme::ON_ACCENT))
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().child(row.message.clone()))
                            .child(detail_line(format!("{kind} · {scope}"), theme::TEXT_MUTED)),
                    )
                    .child(gestures::trigger(row, 34.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(review) = &mut this.home.notice_review {
                            review.toggle(id);
                            cx.notify();
                        }
                    })),
            );
        }
        card.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    button("notice-back", "返回", Tone::Ghost, true).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.home.notice_review = None;
                            this.home.notice = None;
                            cx.notify();
                        },
                    )),
                )
                .child(div().flex_1())
                .when(count > 32, |el| {
                    el.child(detail_line("一次最多 32 条", theme::RECORD))
                })
                .child(
                    button(
                        "notice-prepare",
                        format!("核对停用 · {count}"),
                        Tone::Primary,
                        ready,
                    )
                    .when(ready, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.stage_notices(cx)))
                    }),
                ),
        )
    }
}
