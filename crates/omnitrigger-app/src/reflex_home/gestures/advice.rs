//! 仅在试画没有候选时给出对照，不参与命中、排序或保存。
use super::{Binding, GestureEnding, GestureShape, GESTURE_ACCEPT, GESTURE_CLOSE_MARGIN};
use omnitrigger_core::GestureMismatch;

pub(super) struct Feedback {
    pub text: String,
    pub reference: Option<GestureShape>,
}

impl Feedback {
    pub(super) fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            reference: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Difference {
    Reversed,
    Shape(GestureMismatch),
    Near,
}

struct Example<'a> {
    binding: &'a Binding,
    template: GestureShape,
    difference: Difference,
    relevance: u16,
}

pub(super) fn miss<'a>(
    templates: impl Iterator<Item = (&'a Binding, GestureShape)>,
    drawn: &GestureShape,
    ending: GestureEnding,
) -> Feedback {
    let retry = || Feedback::plain("未命中。请对照下方手势，从圆点画到箭头。");
    let reversed = drawn.reversed();
    let mut examples = Vec::new();
    for (binding, template) in templates {
        // 倒过来达到判重标准才提示起笔反了。形状被否决时，逐点距离仅用来
        // 筛选相近的参考图，不能把它当作运行时得分展示给用户。
        let (difference, relevance) = if template.same_template(&reversed) {
            (Difference::Reversed, template.similarity(&reversed))
        } else {
            match ending.compare(&template, drawn) {
                Err(reason) => (Difference::Shape(reason), template.similarity(drawn)),
                Ok(score) if score < GESTURE_ACCEPT => (Difference::Near, score),
                Ok(_) => continue,
            }
        };
        examples.push(Example {
            binding,
            template,
            difference,
            relevance,
        });
    }
    // 只给最像的画法设置下限。略低于下限的其他画法仍可能让意图不明确。
    let Some(best) = examples
        .iter()
        .max_by_key(|e| (e.relevance, e.binding.spec.id))
        .filter(|e| near(e.relevance))
    else {
        return retry();
    };
    let close: Vec<_> = examples
        .iter()
        .filter(|e| e.relevance + GESTURE_CLOSE_MARGIN >= best.relevance)
        .collect();
    let label = if close.len() == 1 {
        best.binding.message.clone()
    } else {
        if close.iter().any(|e| e.difference != best.difference) {
            return retry();
        }
        let actions = close.iter().map(|e| Some(&e.binding.action));
        let Some(keys) = crate::gesture_choice::shared_shortcut(actions) else {
            return retry();
        };
        keys.display()
    };
    let hint = match best.difference {
        Difference::Reversed => "方向反了，请从圆点起笔，画到箭头。".into(),
        Difference::Shape(reason) => match reason {
            GestureMismatch::TooRound => "转角偏圆，试着画出尖角。",
            GestureMismatch::TooSharp => "转角偏尖，试着沿弧线转弯。",
            GestureMismatch::ExtraTurn if ending == GestureEnding::Hook => {
                "收笔多了回钩，试着在箭头处停笔。"
            }
            GestureMismatch::ExtraTurn => "多了折返，试着沿图示方向画，避免来回。",
            GestureMismatch::MissingTurn => "少了折返，注意图中往回画的那一段。",
            GestureMismatch::GapTooSmall => "起点和终点太近，试着留出更大的开口。",
            GestureMismatch::GapTooLarge => "开口偏大，试着在起点附近收笔。",
            GestureMismatch::DifferentEndpoints => "起点与终点的相对位置不同，注意箭头落在哪里。",
        }
        .into(),
        Difference::Near => format!(
            "相似度 {}.{}%，需要 {}%。请对照图示调整轨迹。",
            best.relevance / 10,
            best.relevance % 10,
            GESTURE_ACCEPT / 10
        ),
    };
    Feedback {
        text: format!("未命中。对照「{label}」，{hint}"),
        reference: Some(best.template),
    }
}

pub(super) fn near(score: u16) -> bool {
    score + 2 * GESTURE_CLOSE_MARGIN >= GESTURE_ACCEPT
}
