//! 手势试画只比较形状，不注册键鼠组合，不提交动作。
use super::*;
use crate::gesture_editor::{review_icon, GestureDraft, PadInput};
use omnitrigger_core::{GestureShape, GESTURE_ACCEPT, GESTURE_CLOSE_MARGIN};

#[cfg(test)]
mod replacement_tests;
#[cfg(test)]
mod tests;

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

fn candidates(preview: &Preview) -> impl Iterator<Item = (u64, GestureShape)> + '_ {
    preview.ids.iter().filter_map(move |&id| {
        if preview.undo || preview.routes.is_some() {
            return None;
        }
        let binding = preview.after(id).filter(|b| b.enabled)?;
        Some((id, shape(binding)?))
    })
}

pub(super) fn has_gestures(preview: &Preview) -> bool {
    candidates(preview).next().is_some()
}

fn compare(preview: &Preview, drawn: &GestureShape) -> Vec<(u64, u16)> {
    rank(candidates(preview), drawn)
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
) -> Vec<(u64, u16)> {
    rank_by(templates, |template| template.match_score(drawn))
}

fn rank_by(
    templates: impl Iterator<Item = (u64, GestureShape)>,
    score_for: impl Fn(&GestureShape) -> u16,
) -> Vec<(u64, u16)> {
    let mut results: Vec<_> = templates
        .map(|(id, template)| (id, score_for(&template)))
        .filter(|(_, score)| *score >= GESTURE_ACCEPT)
        .collect();
    results.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
    if let Some(&(_, best)) = results.first() {
        results.retain(|&(_, score)| score + GESTURE_CLOSE_MARGIN >= best);
    }
    results
}

impl Workspace {
    // 待确认方案也能试画，只有已保存列表可以用这笔生成新方案。
    pub(super) fn replacement_stroke(&self) -> Option<GestureShape> {
        let pad = self.home.practice.as_ref()?;
        if !self.home_idle()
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
        if self.replacement_stroke() != Some(drawn) {
            return;
        }
        if let Some(pad) = &mut self.home.practice {
            pad.keep_original = keep;
            pad.issue = None;
            cx.notify();
        }
    }

    fn stage_stroke(&mut self, id: u64, drawn: GestureShape, cx: &mut Context<Self>) {
        if self.replacement_stroke() != Some(drawn) {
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
        let Some(pad) = &self.home.practice else {
            return Vec::new();
        };
        let Some(drawn) = pad.shape.as_ref() else {
            return Vec::new();
        };
        let saved = || {
            self.triggers
                .bindings()
                .iter()
                .filter(|b| b.enabled)
                .filter_map(|b| Some((b.spec.id, shape(b)?)))
        };
        let full = match &self.home.draft {
            Some(preview) => compare(preview, drawn),
            None => rank(saved(), drawn),
        };
        let Some(variant) = pad.release_variant.as_ref().filter(|_| full.is_empty()) else {
            return full;
        };
        let score = |template: &GestureShape| template.release_score(variant);
        match &self.home.draft {
            Some(preview) => rank_by(candidates(preview), score),
            None => rank_by(saved(), score),
        }
    }

    fn feedback(&self, pad: &GestureDraft, matches: &[(u64, u16)]) -> String {
        if pad.is_drawing() {
            return "松开左键查看结果".into();
        }
        if pad.too_short() {
            return "轨迹太短，请再画长一点".into();
        }
        let Some(drawn) = pad.shape.as_ref() else {
            return "从圆点画到箭头".into();
        };
        let binding = |id| match &self.home.draft {
            Some(preview) => preview.after(id),
            None => self.binding(id),
        };
        let result = match matches {
            [] if self.home.draft.is_none() => {
                format!(
                    "没有手势达到 {}%，可以重画或选下方操作调整。",
                    GESTURE_ACCEPT / 10
                )
            }
            [] => "没有相似的手势，请按图示方向再画一次".into(),
            [(id, score)] => {
                let name = binding(*id).map_or("", |b| b.message.as_str());
                format!("最像「{name}」 · 相似度 {}.{}%", score / 10, score % 10)
            }
            many => {
                let actions = many.iter().map(|&(id, _)| binding(id).map(|b| &b.action));
                match crate::gesture_choice::shared_shortcut(actions) {
                    Some(keys) => format!("{} 个相近手势都对应 {}", many.len(), keys.display()),
                    None => format!("有 {} 个相近的手势，请核对下方标记的组合和范围", many.len()),
                }
            }
        };
        let corrected = pad.release_variant.is_some()
            && matches
                .first()
                .and_then(|&(id, _)| binding(id))
                .and_then(shape)
                .is_some_and(|template| template.match_score(drawn) < GESTURE_ACCEPT);
        if corrected {
            format!("{result}（已忽略松手偏移）")
        } else {
            result
        }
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
        if self.page != Page::Home {
            return;
        }
        let input = if matches!(input, PadInput::Start(..) | PadInput::End(_))
            && needs_pause(self.listener(), self.triggers.bindings())
        {
            PadInput::Cancel
        } else {
            input
        };
        let Some(pad) = &mut self.home.practice else {
            return;
        };
        if pad.input(input) {
            cx.notify();
        }
    }

    pub(super) fn practice_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let open = self.home.practice.is_some();
        let saved = self.home.draft.is_none();
        small(button(
            "home-practice-gesture",
            if open { "收起试画" } else { "试画手势" },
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
        let pad = self.home.practice.as_ref()?;
        if needs_pause(self.listener(), self.triggers.bindings()) {
            return Some(detail_line(
                "已启用单独使用左键的操作。请先暂停监听再试画，完成后恢复监听。",
                theme::RECORD,
            ));
        }
        let editable = self.replacement_stroke();
        let hint = if self.home.draft.is_some() {
            "只按住左键试画。画板只比较本方案中启用的轨迹，不检查应用范围或执行动作。"
        } else if editable.is_some() && pad.keep_original {
            "选「添加这笔」保留原手势。新画法沿用原按键、范围和动作，保存后两条可分别编辑。"
        } else if editable.is_some() {
            "在下方选择「改用这笔」，核对新旧轨迹后确认。鼠标键、范围和动作保持不变。"
        } else {
            "按住左键试画，松开后可调整已保存的手势。这里只比较形状，不执行动作。"
        };
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(detail_line(hint, theme::TEXT_SOFT))
                .child(pad.review_pad(cx))
                .when_some(editable, |el, drawn| {
                    let mut options = theme::segments();
                    for (keep, text) in [(false, "替换原画法"), (true, "保留两种")] {
                        let active = keep == pad.keep_original;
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
                .child(match &pad.issue {
                    Some(reason) => detail_line(reason.clone(), theme::RECORD),
                    None => detail_line(self.feedback(pad, matches), theme::ACCENT),
                }),
        )
    }
}

pub(super) fn badge(matches: &[(u64, u16)], id: u64) -> Option<Div> {
    let (_, score) = matches.iter().find(|(candidate, _)| *candidate == id)?;
    Some(pill(
        format!("相似 {}.{}%", score / 10, score % 10),
        theme::ACCENT,
    ))
}
