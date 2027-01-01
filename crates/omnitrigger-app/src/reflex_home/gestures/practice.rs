//! 对照指定操作连续试画。计数只发生在画板内松开左键时。
use super::*;

pub(super) struct Round {
    pub(super) target: Binding,
    pub(super) hits: u32,
    pub(super) total: u32,
    pub(super) replay: replay::Replay,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Hit,
    Miss,
    Choice,
}

impl Outcome {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Hit => "命中",
            Self::Miss => "未命中",
            Self::Choice => "需选择",
        }
    }
}

impl Round {
    pub(super) fn new(target: Binding) -> Self {
        Self {
            target,
            hits: 0,
            total: 0,
            replay: replay::Replay::default(),
        }
    }

    // 练习只排除确定不可能同时生效的操作，不猜测起笔时的具体前台窗口或位置。
    pub(super) fn competes(&self, item: &Binding) -> bool {
        self.target
            .spec
            .gesture_context_overlaps(&item.spec)
            .unwrap_or(true)
    }

    // 同名操作可能做不同的事。只合并触发条件有交集、按键和时序完全相同的快捷键。
    pub(super) fn accepts(&self, item: &Binding) -> bool {
        self.target == *item
            || (matches!(self.target.action, ActionSpec::SendShortcut(_))
                && item.action == self.target.action
                && self.competes(item))
    }

    pub(super) fn outcome<'a>(
        &self,
        matches: &[(u64, u16)],
        binding: impl Fn(u64) -> Option<&'a Binding>,
    ) -> Outcome {
        let Some(&(first, _)) = matches.first() else {
            return Outcome::Miss;
        };
        if matches.len() > 1 {
            let actions = matches
                .iter()
                .map(|&(id, _)| binding(id).map(|b| &b.action));
            if crate::gesture_choice::shared_shortcut(actions).is_none() {
                return Outcome::Choice;
            }
        }
        if binding(first).is_some_and(|b| self.accepts(b)) {
            Outcome::Hit
        } else {
            Outcome::Miss
        }
    }

    pub(super) fn record(&mut self, outcome: Outcome) {
        if self.total < u32::MAX {
            self.total += 1;
            self.hits += u32::from(outcome == Outcome::Hit);
        }
    }

    pub(super) fn summary(&self) -> String {
        if self.total == 0 {
            return "本轮还未试画".into();
        }
        let total = u64::from(self.total);
        let percent = (100 * u64::from(self.hits) + total / 2) / total;
        format!("命中 {}/{} · {percent}%", self.hits, self.total)
    }

    pub(super) fn miss<'a>(
        &self,
        candidates: impl Iterator<Item = (&'a Binding, GestureShape)>,
        drawn: &GestureShape,
        ending: GestureEnding,
    ) -> Feedback {
        let feedback = advice::miss(candidates.filter(|(b, _)| self.accepts(b)), drawn, ending);
        // 参考画法固定在画板上方，失败时不推荐其他操作。
        if feedback.reference.is_some() {
            Feedback::plain(feedback.text)
        } else {
            Feedback::plain("未命中。请对照上方画法，从圆点画到箭头。")
        }
    }
}

impl Workspace {
    pub(super) fn practice_binding(&self, id: u64) -> Option<&Binding> {
        match &self.home.draft {
            Some(preview) => preview.after(id),
            None => self.binding(id),
        }
    }

    pub(super) fn practice_target(&self, id: u64) -> Option<&Binding> {
        templates(self.home.draft.as_ref(), self.triggers.bindings())
            .find_map(|(b, _)| (b.spec.id == id).then_some(b))
    }

    pub(super) fn set_practice_target(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if self.page != Page::Home || self.home.practice.is_none() {
            return;
        }
        if let Some(id) = id {
            if needs_pause(self.listener(), self.triggers.bindings()) {
                return;
            }
            let Some(target) = self.practice_target(id).cloned() else {
                return;
            };
            self.home.practice = Some(Box::new(Practice {
                round: Some(Round::new(target)),
                ..Practice::default()
            }));
        } else if let Some(practice) = &mut self.home.practice {
            // 可沿用最后一笔手动提出修改，练习本身不生成方案。
            practice.round = None;
        }
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(super) fn finish_practice_stroke(&mut self) {
        let Some(round) = self.home.practice.as_ref().and_then(|p| p.round.as_ref()) else {
            return;
        };
        if self.practice_target(round.target.spec.id) != Some(&round.target) {
            self.home.practice = Some(Box::default());
            return;
        }
        // 同一组输入可触发的其他动作也要参加排名。
        let matches = self.practice_matches();
        let outcome = round.outcome(&matches, |id| self.practice_binding(id));
        let saved = self.home_idle() && !self.home_changes_pending();
        let Some(practice) = &mut self.home.practice else {
            return;
        };
        let Some(round) = &mut practice.round else {
            return;
        };
        round.record(outcome);
        if saved && matches!(round.target.action, ActionSpec::SendShortcut(_)) {
            round.remember(
                &practice.pad,
                outcome,
                matches.is_empty(),
                self.triggers.bindings(),
            );
        }
    }

    pub(in crate::reflex_home) fn can_pick_practice(&self) -> bool {
        self.home.practice.is_some() && !needs_pause(self.listener(), self.triggers.bindings())
    }

    pub(in crate::reflex_home) fn practice_target_button(
        &self,
        item: &Binding,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let id = item.spec.id;
        let active = self
            .home
            .practice
            .as_ref()
            .and_then(|p| p.round.as_ref())
            .is_some_and(|round| {
                // 应用范围只部分重叠时，切换到另一条同快捷键操作可能改变候选。
                round.target == *item && self.practice_target(id) == Some(item)
            });
        small(button(
            ("practice-target", id),
            if active { "练习中" } else { "练习" },
            Tone::Ghost,
            !active,
        ))
        .when(!active, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.set_practice_target(Some(id), cx);
            }))
        })
    }

    pub(super) fn round_header(&self, round: &Round, cx: &mut Context<Self>) -> Div {
        let id = round.target.spec.id;
        let mut icons = div().flex_none().flex().items_center().gap(px(5.));
        let mut count = 1;
        if let Some(route) = shape(&round.target) {
            icons = icons.child(review_icon(route, 44., rgb(theme::ACCENT).into()));
        }
        for (item, route) in templates(self.home.draft.as_ref(), self.triggers.bindings()) {
            if item.spec.id != id && round.accepts(item) {
                count += 1;
                if count <= 3 {
                    icons = icons.child(review_icon(route, 44., rgb(theme::ACCENT).into()));
                }
            }
        }
        let mut name = format!("{} · {}", round.target.message, chord(&round.target));
        if let ActionSpec::SendShortcut(keys) = &round.target.action {
            name.push_str(&format!(" · {}", keys.display()));
        }
        if count > 1 {
            name.push_str(&format!(" · {count} 种画法"));
        }
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icons)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(detail_line(round.summary(), theme::ACCENT)),
            )
            .child(
                small(button(
                    "practice-reset",
                    "重练",
                    Tone::Ghost,
                    round.total > 0,
                ))
                .when(round.total > 0, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.set_practice_target(Some(id), cx);
                    }))
                }),
            )
            .child(
                small(button("practice-free", "自由试画", Tone::Secondary, true)).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.set_practice_target(None, cx);
                    }),
                ),
            )
    }
}
