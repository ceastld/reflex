//! 只回看当前监听配置下的一笔。没有原始坐标，不加入操作历史和练习统计。
use super::*;
use omnitrigger_core::GestureMiss;
use omnitrigger_windows::GestureMissInbox;
use std::rc::Rc;

const RETAIN: Duration = Duration::from_secs(5 * 60);

#[cfg(test)]
#[path = "tests/recent.rs"]
pub(super) mod tests;

struct Pending {
    released_at: Instant,
    miss: GestureMiss,
}

#[derive(Default)]
pub(in crate::reflex_home) struct Recent {
    inbox: Option<GestureMissInbox>,
    latest: Option<Rc<Pending>>,
}

impl Recent {
    fn update(&mut self, next: Option<(Instant, GestureMiss)>, now: Instant) -> bool {
        if let Some((released_at, miss)) =
            next.filter(|(at, _)| now.saturating_duration_since(*at) < RETAIN)
        {
            self.latest = Some(Rc::new(Pending { released_at, miss }));
            return true;
        }
        if self
            .latest
            .as_ref()
            .is_some_and(|old| now.saturating_duration_since(old.released_at) >= RETAIN)
        {
            self.latest = None;
            return true;
        }
        false
    }
}

impl Workspace {
    // 整批换掉收件槽。即使上次监听尚在收尾，也无法将旧笔迹贴到同编号的新绑定上。
    pub(crate) fn reset_gesture_misses(&mut self, inbox: Option<GestureMissInbox>) {
        self.home.recent_gesture = Recent {
            inbox,
            latest: None,
        };
        if self.reviewing_gesture_miss() {
            self.home.practice = None;
        }
    }

    pub(crate) fn poll_gesture_misses(&mut self) -> bool {
        let recent = &mut self.home.recent_gesture;
        let next = recent.inbox.as_ref().and_then(GestureMissInbox::take);
        recent.update(next, Instant::now())
    }

    pub(in crate::reflex_home) fn reviewing_gesture_miss(&self) -> bool {
        self.home
            .practice
            .as_ref()
            .is_some_and(|p| p.missed_candidates.is_some())
    }

    pub(in crate::reflex_home) fn practice_includes(&self, id: u64) -> bool {
        self.home
            .practice
            .as_ref()
            .and_then(|p| p.missed_candidates.as_ref())
            .is_none_or(|ids| ids.contains(&id))
    }

    pub(in crate::reflex_home) fn recent_gesture_entry(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let latest = self.home.recent_gesture.latest.as_ref()?;
        if self.home_changes_pending() || latest.released_at.elapsed() >= RETAIN {
            return None;
        }
        let open = Rc::downgrade(latest);
        let dismiss = open.clone();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(review_icon(
                    latest.miss.shape(),
                    38.,
                    rgb(theme::RECORD).into(),
                ))
                .child(
                    detail_line("最近未命中的中键手势", theme::TEXT_SOFT)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    small(button(
                        "last-gesture-review",
                        "核对这笔",
                        Tone::Secondary,
                        true,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(miss) = open.upgrade() {
                            this.review_or_dismiss_miss(&miss, true, cx);
                        }
                    })),
                )
                .child(
                    small(button("last-gesture-dismiss", "忽略", Tone::Ghost, true)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(miss) = dismiss.upgrade() {
                                this.review_or_dismiss_miss(&miss, false, cx);
                            }
                        }),
                    ),
                ),
        )
    }

    fn review_or_dismiss_miss(
        &mut self,
        expected: &Rc<Pending>,
        review: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.home_idle()
            || self.home_changes_pending()
            || self.home.practice.is_some()
            || !self
                .home
                .recent_gesture
                .latest
                .as_ref()
                .is_some_and(|p| Rc::ptr_eq(p, expected))
        {
            return;
        }
        self.home.recent_gesture.latest = None;
        if review && expected.released_at.elapsed() < RETAIN {
            let mut practice = Practice {
                missed_candidates: Some(expected.miss.candidates().collect()),
                keep_original: true,
                ..Practice::default()
            };
            practice.pad.load(Some(expected.miss.shape()));
            practice.pad.ending = expected.miss.ending();
            self.home.practice = Some(Box::new(practice));
            self.home.scroll.set_offset(point(px(0.), px(0.)));
        }
        cx.notify();
    }

    pub(super) fn missed_gesture_view(&self, practice: &Practice) -> Div {
        let feedback = self.feedback(practice, &[]);
        let hint = if needs_pause(self.listener(), self.triggers.bindings()) {
            "已启用单独使用左键的操作。请先暂停监听再练习或添加画法。"
        } else {
            "选「练习」重新试画，或选「添加这笔」核对方案。确认后保留原画法。"
        };
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when_some(practice.pad.shape, |el, s| {
                        el.child(review_icon(s, 76., rgb(theme::RECORD).into()))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .flex_1()
                            .min_w_0()
                            .child(detail_line("最近未命中的中键手势", theme::TEXT_SOFT))
                            .child(detail_line(feedback.text, theme::TEXT)),
                    )
                    .when_some(feedback.reference, |el, s| {
                        el.child(review_icon(s, 60., rgb(theme::ACCENT).into()))
                    }),
            )
            .child(detail_line(hint, theme::TEXT_SOFT))
            .when_some(practice.issue.clone(), |el, reason| {
                el.child(detail_line(reason, theme::RECORD))
            })
    }
}
