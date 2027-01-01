//! 对照指定操作连续试画。画板内完成的一笔只计一次。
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
    // 只在选中无前缀的中键手势后启用。自由试画和编辑页仍使用左键。
    fn middle_target(&self) -> bool {
        let Some(round) = self.home.practice.as_ref().and_then(|p| p.round.as_ref()) else {
            return false;
        };
        let target = &round.target;
        target.spec.held.is_empty()
            && matches!(
                target.spec.activation,
                Activation::Gesture {
                    button: Button::Mouse(MouseButton::Middle),
                    ..
                }
            )
            && self.practice_target(target.spec.id) == Some(target)
    }

    pub(crate) fn clear_middle_practice(&mut self) {
        if let Some(practice) = self.home.practice.as_mut() {
            practice.middle = None;
        }
    }

    pub(crate) fn sync_middle_practice(&mut self, window: &Window, home: bool) {
        if self.home.practice.is_none() {
            return;
        }
        let enabled = home
            && self.listener() == Listener::Listening
            && self.can_pick_practice()
            && (self.home_idle() || self.home.draft.is_some())
            && self.middle_target()
            && window.is_window_active();
        let Some(practice) = self.home.practice.as_mut() else {
            return;
        };
        if !enabled {
            practice.middle = None;
            return;
        }
        let Some(backend) = self.backend.as_ref() else {
            return;
        };
        if practice
            .middle
            .as_ref()
            .is_some_and(|pad| backend.owns_practice_pad(pad))
        {
            return;
        }
        practice.middle = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => Some(std::rc::Rc::new(
                backend.gesture_practice_pad(handle.hwnd.get()),
            )),
            _ => None,
        };
    }

    pub(crate) fn finish_middle_practice(
        &mut self,
        token: u64,
        released_at: Instant,
        trace: omnitrigger_core::GestureTrace,
        late: bool,
    ) {
        let active = self.home.practice.as_ref().and_then(|p| p.middle.as_ref());
        if self.listener() == Listener::Listening && active.is_some_and(|p| p.accepts(token)) {
            self.apply_middle_stroke(released_at, trace, late);
        }
    }

    pub(super) fn apply_middle_stroke(
        &mut self,
        released_at: Instant,
        trace: omnitrigger_core::GestureTrace,
        late: bool,
    ) {
        if self.page != Page::Home || !self.can_pick_practice() || !self.middle_target() {
            return;
        }
        let Some(practice) = self.home.practice.as_mut() else {
            return;
        };
        // 中键经过后端队列。晚到的旧笔迹不能覆盖后来直接在界面上画的左键笔迹。
        if practice.pad.is_drawing()
            || practice
                .left_started_at
                .is_some_and(|start| released_at <= start)
        {
            return;
        }
        practice.issue = None;
        practice.pad.finish_middle(trace, late);
        self.finish_practice_stroke();
    }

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
            if !self.practice_includes(id) || needs_pause(self.listener(), self.triggers.bindings())
            {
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
            practice.middle = None;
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
