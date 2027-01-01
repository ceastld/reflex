//! 手势试画核对起笔和形状，不注册键鼠组合，不提交动作。
use self::advice::Feedback;
use super::*;
use crate::gesture_editor::{review_icon, GestureDraft, PadInput, StrokeStart};
use omnitrigger_core::{
    GestureCorrection, GestureEnding, GestureShape, GESTURE_ACCEPT, GESTURE_CLOSE_MARGIN,
    GESTURE_MIN_LENGTH_PX, GESTURE_START_MS, GESTURE_START_PX,
};

mod advice;
mod practice;
mod recent;
pub(super) use recent::Recent;
#[cfg(test)]
mod replacement_tests;
mod replay;
#[cfg(test)]
mod tests;

/// 练习成绩和编辑选项仅属于本次试画，收起或重新载入时一并丢弃。
#[derive(Default)]
pub(super) struct Practice {
    pad: GestureDraft,
    missed_candidates: Option<std::collections::BTreeSet<u64>>,
    middle: Option<std::rc::Rc<omnitrigger_windows::GesturePracticePad>>,
    left_started_at: Option<Instant>,
    round: Option<practice::Round>,
    pub(super) issue: Option<String>,
    keep_original: bool,
}

fn shape(binding: &Binding) -> Option<GestureShape> {
    match binding.spec.activation {
        Activation::Gesture { shape, .. } => Some(shape),
        _ => None,
    }
}

/// 保留条件、前缀键和鼠标键，只替换末尾的小轨迹键帽。
pub(super) fn trigger(binding: &Binding, extent: f32) -> Div {
    let mut caps = caps_for(&binding.spec);
    let Some(route) = caps.last().and_then(|cap| cap.gesture) else {
        return combo(&caps, CapSize::Small);
    };
    caps.pop();
    combo(&caps, CapSize::Small).child(
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(theme::plus(CapSize::Small, theme::PLUS))
            .child(
                div()
                    .size(px(extent))
                    .rounded(px(8.))
                    .bg(hsla(theme::ACCENT, 0.08))
                    .child(review_icon(route, extent, rgb(theme::ACCENT).into())),
            ),
    )
}

pub(super) fn previous(before: &Binding, current: &Binding) -> Div {
    if shape(before).is_some() && before.spec != current.spec {
        return div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(detail_line("原来", theme::TEXT_MUTED))
            .child(trigger(before, 38.))
            .child(
                detail_line(describe(before), theme::TEXT_MUTED)
                    .flex_1()
                    .min_w_0(),
            );
    }
    detail_line(
        format!("原来 · {} · {}", chord(before), describe(before)),
        theme::TEXT_MUTED,
    )
}

/// 排名、松手复核和未命中提示只查看同一组画法。预览不混入未改动的手势。
fn templates<'a>(
    preview: Option<&'a Preview>,
    saved: &'a [Binding],
) -> impl Iterator<Item = (&'a Binding, GestureShape)> {
    let live = if preview.is_none() { saved } else { &[] };
    preview
        .into_iter()
        .filter(|p| !p.undo && p.routes.is_none())
        .flat_map(|p| p.ids.iter().filter_map(|&id| p.after(id)))
        .chain(live)
        .filter(|b| b.enabled)
        .filter_map(|b| Some((b, shape(b)?)))
}

pub(super) fn has_gestures(preview: &Preview) -> bool {
    templates(Some(preview), &[]).next().is_some()
}

// 自由试画跨按键查找。指定目标时先筛输入条件，再比较整笔，避免无关满分挡住纠偏。
fn candidates<'a>(
    preview: Option<&'a Preview>,
    saved: &'a [Binding],
    round: Option<&'a practice::Round>,
) -> impl Iterator<Item = (u64, GestureShape)> + 'a {
    templates(preview, saved)
        .filter(move |(item, _)| round.is_none_or(|r| r.competes(item)))
        .map(|(item, route)| (item.spec.id, route))
}

#[cfg(test)]
fn compare(preview: &Preview, drawn: &GestureShape) -> Vec<(u64, u16)> {
    rank(
        templates(Some(preview), &[]).map(|(b, s)| (b.spec.id, s)),
        drawn,
        GestureEnding::Normal,
    )
}

pub(super) fn enabled(binding: &Binding) -> bool {
    binding.enabled && shape(binding).is_some()
}

fn replacement(
    config: &std::path::Path,
    live: &[Binding],
    id: u64,
    drawn: GestureShape,
) -> Result<Request, String> {
    let (mut binding, base) = reflex::for_edit(config, id, live)?;
    let Activation::Gesture { shape, .. } = &mut binding.spec.activation else {
        return Err("这条操作已经不是手势，请刷新后再试。".into());
    };
    if !binding.enabled {
        return Err("这条手势已停用，请刷新后再试。".into());
    }
    if *shape == drawn {
        return Err("这笔和已保存的轨迹相同。".into());
    }
    *shape = drawn;
    Ok(Request {
        title: "调整手势轨迹".into(),
        base: Some(base),
        changes: vec![reflex::binding_value(&binding)],
    })
}

fn additional(
    config: &std::path::Path,
    live: &[Binding],
    id: u64,
    drawn: GestureShape,
) -> Result<Request, String> {
    let mut request = replacement(config, live, id, drawn)?;
    let source = live
        .iter()
        .find(|b| b.spec.id == id)
        .and_then(shape)
        .ok_or("原手势已变化，请刷新后再试。")?;
    // 按注册时的模板判重。实际绘制的宽高补偿不应用于合并配置。
    if source.same_template(&drawn) {
        return Err("这笔与原画法很接近。可直接使用原手势，或选择「替换原画法」。".into());
    }
    let change = request
        .changes
        .first_mut()
        .and_then(|v| v.as_object_mut())
        .ok_or("无法读取手势配置。")?;
    change.remove("id");
    request.title = format!("为操作 #{id} 增加画法，保留原手势");
    Ok(request)
}

/// 确认新增时，展示除编号和形状外完全相同的已有绑定。重新打开方案也能对照。
pub(super) fn retained_strokes(preview: &Preview, added: &Binding) -> Option<Div> {
    if preview.undo || preview.ids.len() != 1 || !enabled(added) {
        return None;
    }
    let mut candidate = added.clone();
    let mut row = div().flex().items_center().gap(px(8.));
    let mut count = 0;
    for old in &preview.next {
        let Some(original) = shape(old) else { continue };
        if old.spec.id == added.spec.id {
            continue;
        }
        candidate.spec.id = old.spec.id;
        if let Activation::Gesture { shape, .. } = &mut candidate.spec.activation {
            *shape = original;
        }
        if &candidate == old {
            count += 1;
            if count <= 3 {
                row = row.child(review_icon(original, 38., rgb(theme::ACCENT).into()));
            }
        }
    }
    (count > 0).then(|| {
        row.child(detail_line(
            format!("原有 {count} 种画法保留，新增后分别编辑。"),
            theme::TEXT_MUTED,
        ))
    })
}

// 低级 Hook 先于 GPUI 收到鼠标事件。已有的单左键绑定可能在画板收到按下前触发。
fn needs_pause(listener: Listener, bindings: &[Binding]) -> bool {
    if matches!(
        listener,
        Listener::Paused | Listener::Offline | Listener::Suspended
    ) {
        return false;
    }
    bindings.iter().any(|b| {
        let spec = &b.spec;
        let button = match spec.activation {
            Activation::Press(button)
            | Activation::Hold { button, .. }
            | Activation::Drag { button, .. }
            | Activation::Gesture { button, .. } => button,
            Activation::Wheel(_) => return false,
        };
        b.enabled && spec.held.is_empty() && button == Button::Mouse(MouseButton::Left)
    })
}

fn rank(
    templates: impl Iterator<Item = (u64, GestureShape)>,
    drawn: &GestureShape,
    ending: GestureEnding,
) -> Vec<(u64, u16)> {
    rank_by(templates, |template| ending.score(template, drawn))
}

fn rank_by(
    templates: impl Iterator<Item = (u64, GestureShape)>,
    score_for: impl Fn(&GestureShape) -> u16,
) -> Vec<(u64, u16)> {
    rank_scores(templates.map(|(id, template)| (id, score_for(&template))))
}

fn rank_scores(scores: impl Iterator<Item = (u64, u16)>) -> Vec<(u64, u16)> {
    let mut results: Vec<_> = scores
        .filter(|(_, score)| *score >= GESTURE_ACCEPT)
        .collect();
    results.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
    if let Some(&(_, best)) = results.first() {
        results.retain(|&(_, score)| score + GESTURE_CLOSE_MARGIN >= best);
    }
    results
}

// 试画和添加画法前的回放都先看完整轨迹。第二个返回值表示是否进入过纠偏。
fn compare_stroke<I: Iterator<Item = (u64, GestureShape)>>(
    candidates: impl Fn() -> I,
    drawn: &GestureShape,
    corrections: &[GestureCorrection],
    start: StrokeStart,
    ending: GestureEnding,
) -> (Vec<(u64, u16)>, bool) {
    if matches!(start, StrokeStart::TooSmall | StrokeStart::Late) {
        return (Vec::new(), false);
    }
    let full = rank(candidates(), drawn, ending);
    if start == StrokeStart::CompactArc {
        // 先检查整笔的近候选，再检查小弧线。不同画法即使发同一个快捷键也不能合并。
        // 试画跨范围比较，没有前台优先级，同形的多条绑定仍一起展示。
        // 同形判断不具传递性，逐对核对，避免列表顺序改变结果。
        let mut checked = Vec::new();
        for (_, route) in candidates().filter(|(id, _)| full.iter().any(|(hit, _)| hit == id)) {
            if checked.contains(&route) {
                continue;
            }
            if !route.matches_compact_arc(drawn)
                || checked.iter().any(|other| !route.same_template(other))
            {
                return (Vec::new(), false);
            }
            checked.push(route);
        }
        return (full, false);
    }
    if !full.is_empty() {
        return (full, false);
    }
    for correction in corrections {
        let matches = rank_by(candidates(), |template| correction.score(template));
        if !matches.is_empty() {
            return (matches, true);
        }
    }
    (full, !corrections.is_empty())
}

impl Workspace {
    // 待确认方案也能试画，只有已保存列表可以用这笔生成新方案。
    pub(super) fn replacement_stroke(&self) -> Option<GestureShape> {
        let practice = self.home.practice.as_ref()?;
        let pad = &practice.pad;
        if !self.home_idle()
            || practice.round.is_some()
            || self.home_changes_pending()
            || pad.is_drawing()
            || pad.too_short()
            || needs_pause(self.listener(), self.triggers.bindings())
        {
            return None;
        }
        pad.shape
    }

    fn keep_stroke(&mut self, drawn: GestureShape, keep: bool, cx: &mut Context<Self>) {
        if self.reviewing_gesture_miss() || self.replacement_stroke() != Some(drawn) {
            return;
        }
        if let Some(pad) = &mut self.home.practice {
            pad.keep_original = keep;
            pad.issue = None;
            cx.notify();
        }
    }

    fn stage_stroke(&mut self, id: u64, drawn: GestureShape, cx: &mut Context<Self>) {
        if !self.practice_includes(id) || self.replacement_stroke() != Some(drawn) {
            return;
        }
        let build = if self.home.practice.as_ref().is_some_and(|p| p.keep_original) {
            additional
        } else {
            replacement
        };
        let request = build(&settings::path(), self.triggers.bindings(), id, drawn);
        match request {
            Ok(request) => self.stage_home(request, cx),
            Err(reason) => {
                self.home.scroll.set_offset(point(px(0.), px(0.)));
                if let Some(pad) = &mut self.home.practice {
                    pad.issue = Some(reason);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn stroke_button(
        &self,
        item: &Binding,
        drawn: GestureShape,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let id = item.spec.id;
        let changed = shape(item) != Some(drawn);
        let keep = self.home.practice.as_ref().is_some_and(|p| p.keep_original);
        small(button(
            ("home-use-stroke", id),
            if !changed {
                "轨迹相同"
            } else if keep {
                "添加这笔"
            } else {
                "改用这笔"
            },
            Tone::Secondary,
            changed,
        ))
        .when(changed, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if this
                    .home
                    .practice
                    .as_ref()
                    .is_some_and(|p| p.keep_original == keep)
                {
                    this.stage_stroke(id, drawn, cx);
                }
            }))
        })
    }

    // 使用当前页面的绑定，避免刷新后把上一个版本的分数贴到同编号的新动作上。
    pub(super) fn practice_matches(&self) -> Vec<(u64, u16)> {
        let Some(practice) = &self.home.practice else {
            return Vec::new();
        };
        // 回看只解释已发生的漏判，不在新的前台环境下重新派发或改判。
        if practice.missed_candidates.is_some() {
            return Vec::new();
        }
        let pad = &practice.pad;
        let Some(drawn) = pad.shape.as_ref() else {
            return Vec::new();
        };
        compare_stroke(
            || {
                candidates(
                    self.home.draft.as_ref(),
                    self.triggers.bindings(),
                    practice.round.as_ref(),
                )
            },
            drawn,
            &pad.corrections,
            pad.start,
            pad.ending,
        )
        .0
    }

    fn feedback(&self, practice: &Practice, matches: &[(u64, u16)]) -> Feedback {
        let pad = &practice.pad;
        let round = practice.round.as_ref();
        if pad.is_drawing() {
            return Feedback::plain("松开左键查看结果");
        }
        let prefix = if round.is_some() { "未命中 · " } else { "" };
        if pad.start == StrokeStart::Late {
            return Feedback::plain(format!(
                "{prefix}起笔太慢，按下后请在 {GESTURE_START_MS} 毫秒内移出 {GESTURE_START_PX} 个物理像素"
            ));
        }
        if pad.too_short() {
            return Feedback::plain(format!(
                "{prefix}轨迹太短，请画长一点，至少 {GESTURE_MIN_LENGTH_PX} 个物理像素"
            ));
        }
        let Some(drawn) = pad.shape.as_ref() else {
            return Feedback::plain("从圆点画到箭头");
        };
        if matches.is_empty() && pad.start != StrokeStart::Normal {
            return Feedback::plain(format!(
                "{prefix}请画大一点，至少离开按下点 {GESTURE_START_PX} 个物理像素，避免被当成点击"
            ));
        }
        let binding = |id| self.practice_binding(id);
        let result = match matches {
            [] => {
                let candidates = templates(self.home.draft.as_ref(), self.triggers.bindings())
                    .filter(|(b, _)| self.practice_includes(b.spec.id));
                return match round {
                    Some(round) => round.miss(candidates, drawn, pad.ending),
                    None => advice::miss(candidates, drawn, pad.ending),
                };
            }
            [(id, score)] => {
                let name = binding(*id).map_or("", |b| b.message.as_str());
                // 偏斜尖角和短边复核只返回门槛分，不把它显示成实测相似度。
                if *score == GESTURE_ACCEPT {
                    format!("匹配「{name}」")
                } else {
                    format!("最像「{name}」 · 相似度 {}.{}%", score / 10, score % 10)
                }
            }
            many => {
                let actions = many.iter().map(|&(id, _)| binding(id).map(|b| &b.action));
                match crate::gesture_choice::shared_shortcut(actions) {
                    Some(keys) => format!("{} 个相近手势都对应 {}", many.len(), keys.display()),
                    None => format!("有 {} 个相近的手势，请核对下方标记的组合和范围", many.len()),
                }
            }
        };
        let result = match round {
            Some(round) => format!("{} · {result}", round.outcome(matches, binding).label()),
            None => result,
        };
        let correction = matches
            .first()
            .and_then(|&(id, _)| binding(id))
            .and_then(shape)
            .filter(|template| pad.ending.score(template, drawn) < GESTURE_ACCEPT)
            .and_then(|template| {
                pad.corrections
                    .iter()
                    .find(|c| c.score(&template) >= GESTURE_ACCEPT)
            });
        Feedback::plain(match correction {
            Some(GestureCorrection::Start(_)) => format!("{result}（已忽略起笔偏移）"),
            Some(GestureCorrection::Release(_)) => format!("{result}（已忽略松手偏移）"),
            Some(GestureCorrection::OffCenter(_)) => format!("{result}（已识别偏斜尖角）"),
            Some(GestureCorrection::UnevenTip(_)) => format!("{result}（已识别两边不等长的尖角）"),
            Some(GestureCorrection::TiltedArc(_)) => format!("{result}（已识别倾斜的弧线开口）"),
            Some(GestureCorrection::TiltedCorner { .. }) => format!("{result}（已识别倾斜的直角）"),
            Some(GestureCorrection::SmallJitter(_)) => format!("{result}（已忽略中途轻微抖动）"),
            Some(GestureCorrection::CornerJitter { .. }) => {
                format!("{result}（已忽略直角手势的轻微抖动）")
            }
            Some(GestureCorrection::CornerRelease { .. }) => {
                format!("{result}（已忽略直角手势的抖动和松手偏移）")
            }
            Some(GestureCorrection::Smoothed(_)) => format!("{result}（已减轻连续抖动的影响）"),
            Some(GestureCorrection::AlignedArc(_)) => format!("{result}（已对齐弧线两端）"),
            Some(GestureCorrection::ShortFirst { .. }) => format!("{result}（已识别较短的第一段）"),
            Some(GestureCorrection::ShortLast { .. }) => format!("{result}（已识别较短的第二段）"),
            None => result,
        })
    }

    fn toggle_practice(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Home {
            return;
        }
        if self.home.practice.take().is_none() {
            let available = match &self.home.draft {
                Some(preview) => has_gestures(preview),
                None => self.home_idle() && self.triggers.bindings().iter().any(enabled),
            };
            if !available {
                return;
            }
            self.home.practice = Some(Box::default());
        }
        cx.notify();
    }

    pub(crate) fn review_gesture_input(&mut self, input: PadInput, cx: &mut Context<Self>) {
        if self.page != Page::Home || self.reviewing_gesture_miss() {
            return;
        }
        let input = if matches!(input, PadInput::Start(..) | PadInput::End(_))
            && needs_pause(self.listener(), self.triggers.bindings())
        {
            PadInput::Cancel
        } else {
            input
        };
        let Some(practice) = &mut self.home.practice else {
            return;
        };
        if matches!(input, PadInput::Start(..)) {
            practice.issue = None;
            practice.left_started_at = Some(Instant::now());
        }
        if practice.pad.input(input) {
            if matches!(input, PadInput::End(Some(_))) && practice.round.is_some() {
                self.finish_practice_stroke();
            }
            cx.notify();
        }
    }

    pub(super) fn practice_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let open = self.home.practice.is_some();
        let saved = self.home.draft.is_none();
        small(button(
            "home-practice-gesture",
            if self.reviewing_gesture_miss() {
                "结束核对"
            } else if open {
                "收起试画"
            } else {
                "试画手势"
            },
            Tone::Secondary,
            true,
        ))
        .flex_none()
        .on_click(cx.listener(move |this, _, _, cx| {
            if this.home.practice.is_some() == open && this.home.draft.is_none() == saved {
                this.toggle_practice(cx)
            }
        }))
    }

    pub(super) fn practice_view(
        &self,
        matches: &[(u64, u16)],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let practice = self.home.practice.as_ref()?;
        let pad = &practice.pad;
        if practice.missed_candidates.is_some() {
            return Some(self.missed_gesture_view(practice));
        }
        if needs_pause(self.listener(), self.triggers.bindings()) {
            return Some(detail_line(
                "已启用单独使用左键的操作。请先暂停监听再试画，完成后恢复监听。",
                theme::RECORD,
            ));
        }
        if practice
            .round
            .as_ref()
            .is_some_and(|round| self.practice_target(round.target.spec.id) != Some(&round.target))
        {
            return Some(detail_line(
                "练习目标已变化，请重新选择或收起试画。",
                theme::RECORD,
            ));
        }
        let editable = self.replacement_stroke();
        let hint = if practice.middle.is_some() {
            "在画板内单独按住中键或左键画，画板内松开只看结果。画板外起笔和组合键照常使用。"
        } else if practice.round.is_some() {
            if self.home.draft.is_some() {
                "按住左键练习。只比较方案中按键相同、范围可能重叠的手势，不执行动作。"
            } else {
                "按住左键练习。只比较按键相同、范围可能重叠的手势，不执行动作。自由试画可调整最后一笔。"
            }
        } else if self.home.draft.is_some() {
            "按住左键试画，或选下方「练习」统计命中。只比较本方案中启用的画法，不执行动作。"
        } else if editable.is_some() && matches.is_empty() && pad.start != StrokeStart::Normal {
            "按下后立即移动，把手势画大一点。修改画法不会改变起笔时限和距离。"
        } else if editable.is_some() && practice.keep_original {
            "选「添加这笔」保留原手势。新画法沿用原按键、范围和动作，保存后两条可分别编辑。"
        } else if editable.is_some() && matches.is_empty() {
            "可直接重画。想保留原手势并增加这笔，选「保留两种」，再到对应操作点「添加这笔」。"
        } else if editable.is_some() {
            "在下方选择「改用这笔」，核对新旧轨迹后确认。鼠标键、范围和动作保持不变。"
        } else {
            "按住左键试画，或选下方「练习」统计命中。这里只检查起笔和形状，不执行动作。"
        };
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when_some(practice.round.as_ref(), |el, round| {
                    el.child(self.round_header(round, cx))
                })
                .child(detail_line(hint, theme::TEXT_SOFT))
                .child(pad.review_pad(practice.middle.as_ref().map(std::rc::Rc::downgrade), cx))
                .when_some(editable, |el, drawn| {
                    let mut options = theme::segments();
                    for (keep, text) in [(false, "替换原画法"), (true, "保留两种")] {
                        let active = keep == practice.keep_original;
                        options = options.child(
                            theme::segment(("practice-mode", usize::from(keep)), text, active)
                                .when(!active, |option| {
                                    option.on_click(cx.listener(move |this, _, _, cx| {
                                        this.keep_stroke(drawn, keep, cx);
                                    }))
                                }),
                        );
                    }
                    el.child(div().flex().child(options))
                })
                .child(match &practice.issue {
                    Some(reason) => detail_line(reason.clone(), theme::RECORD),
                    None => {
                        let feedback = self.feedback(practice, matches);
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when_some(feedback.reference, |el, route| {
                                el.child(review_icon(route, 44., rgb(theme::ACCENT).into()))
                            })
                            .child(detail_line(feedback.text, theme::ACCENT).flex_1().min_w_0())
                    }
                })
                .children(self.practice_suggestion_view(cx)),
        )
    }
}

pub(super) fn badge(matches: &[(u64, u16)], id: u64) -> Option<Div> {
    let (_, score) = matches.iter().find(|(candidate, _)| *candidate == id)?;
    let label = if *score == GESTURE_ACCEPT {
        "匹配".to_owned()
    } else {
        format!("相似 {}.{}%", score / 10, score % 10)
    };
    Some(pill(label, theme::ACCENT))
}
