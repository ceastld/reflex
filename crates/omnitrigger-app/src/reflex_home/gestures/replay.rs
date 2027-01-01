//! 仅用当前练习中最近的几笔验证一条新增画法，不监听日常输入。
use super::practice::{Outcome, Round};
use super::*;
use omnitrigger_core::GestureMismatch;
use std::collections::VecDeque;

const WINDOW: usize = 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Suggestion {
    pub(super) id: u64,
    pub(super) drawn: GestureShape,
    pub(super) before: usize,
    pub(super) after: usize,
    pub(super) total: usize,
}

struct Attempt {
    drawn: Option<GestureShape>,
    start: StrokeStart,
    ending: GestureEnding,
    corrections: Vec<GestureCorrection>,
    outcome: Outcome,
    empty: bool,
}

#[derive(Default)]
pub(super) struct Replay {
    recent: VecDeque<Attempt>,
    pub(super) suggestion: Option<Suggestion>,
}

struct Baseline<'a> {
    attempt: &'a Attempt,
    matches: Vec<(u64, u16)>,
    corrected: bool,
}

impl Baseline<'_> {
    // 多一个候选只会提高最高分，原来落在选择范围之外的候选不会再次入围。
    // 新画法若直接命中，整笔优先，原先通过纠偏入围的所有候选均作废。
    fn with_extra(
        &self,
        id: u64,
        template: GestureShape,
        current: &[(u64, GestureShape)],
    ) -> Vec<(u64, u16)> {
        let Some(drawn) = self.attempt.drawn else {
            return Vec::new();
        };
        if self.attempt.start == StrokeStart::CompactArc || self.attempt.corrections.len() > 1 {
            // 新画法可能使小弧线产生歧义，也可能在更早一轮复核中命中，
            // 两种情况都需要按同一组候选重新比较。
            return compare_stroke(
                || current.iter().copied().chain([(id, template)]),
                &drawn,
                &self.attempt.corrections,
                self.attempt.start,
                self.attempt.ending,
            )
            .0;
        }
        let mut score = self.attempt.ending.score(&template, &drawn);
        if self.corrected {
            if score >= GESTURE_ACCEPT {
                return vec![(id, score)];
            }
            score = self
                .attempt
                .corrections
                .first()
                .map_or(0, |c| c.score(&template));
        }
        rank_scores(self.matches.iter().copied().chain([(id, score)]))
    }
}

impl Round {
    pub(super) fn remember(
        &mut self,
        pad: &GestureDraft,
        outcome: Outcome,
        empty: bool,
        live: &[Binding],
    ) {
        if self.replay.recent.len() == WINDOW {
            self.replay.recent.pop_front();
        }
        self.replay.recent.push_back(Attempt {
            // 没有及时起笔或跨度不足的漏判计入总数，不用来推荐新画法。
            drawn: pad
                .shape
                .filter(|_| !empty || pad.start == StrokeStart::Normal),
            start: pad.start,
            ending: pad.ending,
            corrections: pad.corrections.clone(),
            outcome,
            empty,
        });
        self.replay.suggestion = self.suggest(live);
    }

    // 用实际评分寻找接近目标的漏判。反向判重或被形状检查判零的笔迹不作为候选。
    fn plausible(&self, drawn: GestureShape, live: &[Binding]) -> bool {
        let mut target = 0;
        let mut other = 0;
        let mut turn_mismatch = 0;
        for item in live {
            let Some(template) = shape(item) else {
                continue;
            };
            if !self.competes(item) {
                continue;
            }
            if !item.enabled {
                if template.same_template(&drawn) {
                    return false;
                }
                continue;
            }
            if self.accepts(item) {
                if template.same_template(&drawn.reversed()) {
                    return false;
                }
                // 和试画提示一样，形状被否决时仅用逐点相似度选择参考画法。
                // 最像的画法已指出折返或转角尖圆不符，不能借同快捷键的其他画法推荐。
                match template.compare_stroke(&drawn) {
                    Ok(score) => target = target.max(score),
                    Err(
                        GestureMismatch::ExtraTurn
                        | GestureMismatch::MissingTurn
                        | GestureMismatch::TooRound
                        | GestureMismatch::TooSharp,
                    ) => {
                        turn_mismatch = turn_mismatch.max(template.similarity(&drawn));
                    }
                    Err(_) => {}
                }
            } else {
                other = other.max(template.match_score(&drawn));
            }
        }
        advice::near(target)
            && target < GESTURE_ACCEPT
            && target > other + GESTURE_CLOSE_MARGIN
            && turn_mismatch < target
    }

    fn suggest(&self, live: &[Binding]) -> Option<Suggestion> {
        let recent = &self.replay.recent;
        let misses: Vec<_> = recent
            .iter()
            // 回钩参与整轮回放，但模板无法记录采样间隔内的回钩，不能据此推荐新画法。
            .filter(|a| a.empty && a.outcome == Outcome::Miss && a.ending == GestureEnding::Normal)
            .filter_map(|a| a.drawn)
            .collect();
        if misses.len() < 2 || !matches!(self.target.action, ActionSpec::SendShortcut(_)) {
            return None;
        }
        let candidates: Vec<_> = misses
            .into_iter()
            .filter(|&d| self.plausible(d, live))
            .collect();
        if candidates.len() < 2 {
            return None;
        }
        // 临时编号只用于本次回放，不向服务分配真实编号。
        let extra = live.iter().map(|b| b.spec.id).max()?.checked_add(1)?;
        let lookup = |id| {
            if id == extra {
                Some(&self.target)
            } else {
                live.iter().find(|b| b.spec.id == id)
            }
        };
        if lookup(self.target.spec.id) != Some(&self.target) {
            return None;
        }
        // 原画法与加入新画法后的整轮重算共用同一组手势，临时编号仍在完整列表分配。
        let current: Vec<_> = super::candidates(None, live, Some(self)).collect();
        let mut baseline = Vec::new();
        for attempt in recent {
            let Some(drawn) = &attempt.drawn else {
                continue;
            };
            let (matches, corrected) = compare_stroke(
                || current.iter().copied(),
                drawn,
                &attempt.corrections,
                attempt.start,
                attempt.ending,
            );
            if matches.is_empty() != attempt.empty
                || self.outcome(&matches, lookup) != attempt.outcome
            {
                return None;
            }
            baseline.push(Baseline {
                attempt,
                matches,
                corrected,
            });
        }
        let before = recent.iter().filter(|a| a.outcome == Outcome::Hit).count();
        candidates
            .iter()
            .copied()
            .filter_map(|drawn| {
                // 至少还有另一笔支持该模板，不能只拿自身的满分当证据。
                if candidates
                    .iter()
                    .filter(|d| drawn.same_template(d))
                    .take(2)
                    .count()
                    < 2
                {
                    return None;
                }
                let mut after = 0;
                for sample in &baseline {
                    let result = sample.with_extra(extra, drawn, &current);
                    let hit = self.outcome(&result, lookup) == Outcome::Hit;
                    // 不损失原有命中，也不抢走其他操作或改变原有的选择结果。
                    if sample.attempt.outcome == Outcome::Hit {
                        if !hit {
                            return None;
                        }
                    } else if !sample.matches.is_empty() && result != sample.matches {
                        return None;
                    }
                    after += usize::from(hit);
                }
                (after >= before + 2).then_some(Suggestion {
                    id: self.target.spec.id,
                    drawn,
                    before,
                    after,
                    total: recent.len(),
                })
            })
            .max_by_key(|s| s.after)
    }
}

impl Workspace {
    pub(super) fn practice_suggestion(&self) -> Option<Suggestion> {
        let practice = self.home.practice.as_ref()?;
        let round = practice.round.as_ref()?;
        if !self.home_idle()
            || self.home_changes_pending()
            || practice.pad.is_drawing()
            || !self.can_pick_practice()
            || self.practice_target(round.target.spec.id) != Some(&round.target)
            || self
                .action_unavailable_reason(&round.target.action)
                .is_some()
        {
            return None;
        }
        round.replay.suggestion
    }

    pub(super) fn stage_practice_suggestion(
        &mut self,
        expected: Suggestion,
        cx: &mut Context<Self>,
    ) {
        if self.practice_suggestion() != Some(expected) {
            return;
        }
        let live = self.triggers.bindings();
        let current = self
            .home
            .practice
            .as_ref()
            .and_then(|p| p.round.as_ref())
            .and_then(|round| round.suggest(live));
        if current != Some(expected) {
            return;
        }
        let request = additional(&settings::path(), live, expected.id, expected.drawn);
        match request {
            Ok(request) => self.stage_home(request, cx),
            Err(reason) => {
                if let Some(practice) = &mut self.home.practice {
                    practice.issue = Some(reason);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn practice_suggestion_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let suggestion = self.practice_suggestion()?;
        let text = format!(
            "保留原手势，加上这笔后，最近 {} 笔回放命中 {} → {} 次。",
            suggestion.total, suggestion.before, suggestion.after
        );
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(review_icon(
                    suggestion.drawn,
                    44.,
                    rgb(theme::ACCENT).into(),
                ))
                .child(detail_line(text, theme::TEXT_SOFT).flex_1().min_w_0())
                .child(
                    small(button(
                        "practice-review-add",
                        "核对新画法",
                        Tone::Secondary,
                        true,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stage_practice_suggestion(suggestion, cx);
                    })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weaker_shortcut_alias_cannot_override_turn_feedback() {
        use super::super::tests::{draft, gesture, SMALL_U};
        let binding = |points: &[(i32, i32)]| {
            let mut item = gesture("middle", 1000);
            item["activation"]["value"]["shape"] = json!(points);
            item["action"]["keys"] = json!([162, 86]);
            item
        };
        let suggest = |live: &[Binding], target: &Binding, drawn| {
            let mut round = Round::new(target.clone());
            let mut pad = GestureDraft::default();
            pad.load(Some(drawn));
            for _ in 0..2 {
                round.remember(&pad, Outcome::Miss, true, live);
            }
            round.replay.suggestion
        };
        let v = &[(0, 0), (50, 100), (100, 0)][..];
        let w = &[(0, 0), (25, 100), (50, 70), (75, 100), (100, 0)][..];
        let u = SMALL_U.map(|[x, y]| (x, y));
        for (reference, drawn, x, reason) in [
            (v, w, 15, GestureMismatch::ExtraTurn),
            (w, v, 4, GestureMismatch::MissingTurn),
            (v, &u, 10, GestureMismatch::TooRound),
            (&u, v, 4, GestureMismatch::TooSharp),
        ] {
            let near = [(0, 0), (x, 100), (100, 0)];
            let preview = draft(vec![binding(reference), binding(&near)]);
            let live = &preview.next;
            let target = |i: usize| preview.after(preview.ids[i]).unwrap();
            let reference = shape(target(0)).unwrap();
            let drawn = GestureShape::from_polyline(drawn).unwrap();
            assert_eq!(reference.compare_stroke(&drawn), Err(reason));
            let score = shape(target(1)).unwrap().match_score(&drawn);
            assert!(advice::near(score) && score < GESTURE_ACCEPT);
            assert!(reference.similarity(&drawn) > score + GESTURE_CLOSE_MARGIN);
            let feedback = advice::miss(templates(None, live), &drawn, GestureEnding::Normal);
            assert_eq!(feedback.reference, Some(reference));
            for i in 0..2 {
                assert!(suggest(live, target(i), drawn).is_none());
            }
        }

        // 只是尖点偏得较远的 V 仍可由两次漏判产生建议。
        let preview = draft(vec![binding(v), binding(&[(0, 0), (15, 100), (100, 0)])]);
        let target = preview.after(preview.ids[0]).unwrap();
        let offset = GestureShape::from_polyline(&[(0, 0), (96, 100), (100, 0)]).unwrap();
        assert_eq!(
            suggest(&preview.next, target, offset).unwrap().drawn,
            offset
        );
    }

    #[test]
    fn adding_an_alias_can_prevent_a_compact_arc_from_starting() {
        use super::super::tests::{draft, gesture, SMALL_C};
        let mut item = gesture("middle", 1000);
        item["activation"]["value"]["shape"] =
            json!([[75, 0], [20, 0], [0, 30], [0, 70], [20, 100], [75, 100]]);
        let preview = draft(vec![item]);
        let id = preview.ids[0];
        let live = &preview.next;
        let wide = GestureShape::from_polyline(&[
            (120, 10),
            (80, 0),
            (30, 8),
            (3, 27),
            (0, 53),
            (5, 80),
            (40, 96),
            (80, 100),
            (120, 90),
            (135, 72),
        ])
        .unwrap();
        let drawn = GestureShape::from_polyline(&SMALL_C.map(|[x, y]| (x, y))).unwrap();
        let start = StrokeStart::CompactArc;
        let round = Round::new(preview.after(id).unwrap().clone());
        let current: Vec<_> = candidates(None, live, Some(&round)).collect();
        let (matches, corrected) = compare_stroke(
            || current.iter().copied(),
            &drawn,
            &[],
            start,
            GestureEnding::Normal,
        );
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, id);
        assert!(wide.match_score(&drawn) >= GESTURE_ACCEPT && !wide.matches_compact_arc(&drawn));
        assert!(compare_stroke(
            || [(id, wide)].into_iter(),
            &drawn,
            &[],
            start,
            GestureEnding::Normal
        )
        .0
        .is_empty());
        let attempt = Attempt {
            drawn: Some(drawn),
            start,
            ending: GestureEnding::Normal,
            corrections: Vec::new(),
            outcome: Outcome::Hit,
            empty: false,
        };
        let baseline = Baseline {
            attempt: &attempt,
            matches,
            corrected,
        };
        assert!(baseline.with_extra(id + 1, wide, &current).is_empty());
        assert_eq!(
            baseline.with_extra(id + 1, wide.reversed(), &current),
            baseline.matches
        );
    }

    #[test]
    fn adding_a_tip_template_takes_priority_over_a_previous_corner_retry() {
        let back = GestureShape::from_polyline(&[(200, 100), (0, 100), (0, 0)]).unwrap();
        let tip = GestureShape::from_polyline(&[(100, 0), (50, 100), (0, 0)]).unwrap();
        for points in [
            [(97, -31), (0, 0), (-12, -39)],
            [(90, -26), (0, 0), (-13, -40)],
        ] {
            let mut trace = omnitrigger_core::GestureTrace::new(points[0]);
            trace.push(points[1]);
            trace.push(points[2]);
            let (full, corrections) = trace.shape_with_retries().unwrap();
            let attempt = Attempt {
                drawn: Some(full),
                start: StrokeStart::Normal,
                ending: trace.ending(),
                corrections: corrections.collect(),
                outcome: Outcome::Hit,
                empty: false,
            };
            assert_eq!(attempt.corrections.len(), 2);
            for (original, extra, expected) in [
                (back, tip, (8, GESTURE_ACCEPT)),
                (tip, back, (7, GESTURE_ACCEPT)),
                (back, full, (8, 1000)),
            ] {
                let current = [(7, original)];
                let (matches, corrected) = compare_stroke(
                    || current.iter().copied(),
                    &full,
                    &attempt.corrections,
                    attempt.start,
                    attempt.ending,
                );
                assert_eq!(matches, [(7, GESTURE_ACCEPT)]);
                let baseline = Baseline {
                    attempt: &attempt,
                    matches,
                    corrected,
                };
                assert_eq!(baseline.with_extra(8, extra, &current), [expected]);
            }
        }
    }

    #[test]
    fn incremental_replay_matches_a_fresh_comparison_including_corrections() {
        let v = GestureShape::from_polyline(&[(0, 0), (8, 14), (16, 0)]).unwrap();
        let full = GestureShape::from_polyline(&[(0, 0), (8, 14), (16, 0), (16, 4)]).unwrap();
        let other = v.reversed();
        let attempt = Attempt {
            drawn: Some(full),
            start: StrokeStart::Normal,
            ending: GestureEnding::Normal,
            corrections: vec![GestureCorrection::Release(v)],
            outcome: Outcome::Hit,
            empty: false,
        };
        for original in [v, full, other] {
            let (matches, corrected) = compare_stroke(
                || [(7, original)].into_iter(),
                &full,
                &attempt.corrections,
                attempt.start,
                attempt.ending,
            );
            let baseline = Baseline {
                attempt: &attempt,
                matches,
                corrected,
            };
            for extra in [v, full, other] {
                let (expected, _) = compare_stroke(
                    || [(7, original), (8, extra)].into_iter(),
                    &full,
                    &attempt.corrections,
                    attempt.start,
                    attempt.ending,
                );
                assert_eq!(baseline.with_extra(8, extra, &[]), expected);
            }
        }
    }
}
