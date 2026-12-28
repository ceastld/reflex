use crate::{
    eaclip::Verb,
    settings::{self, Binding},
};
use omnitrigger_core::{Activation, Button, TriggerSpec};

const CAPS: Button = Button::Key(0x14);

fn key(letter: u8) -> Button {
    Button::Key(u16::from(letter))
}

// 推荐时连不同应用和已停用的组合也避开，避免同一按法在别处产生不同效果。
fn occupied(spec: &TriggerSpec, letter: Button) -> bool {
    if spec.held.contains(&CAPS) && spec.held.contains(&letter) {
        return true; // 这两个键已经是另一个组合的前缀。
    }
    match spec.activation {
        Activation::Press(button) | Activation::Hold { button, .. } => {
            (spec.held.is_empty() && button == CAPS) || (spec.held == [CAPS] && button == letter)
        }
        _ => false,
    }
}

pub(super) fn suggestions(bindings: &[Binding], draft: &TriggerSpec, verb: Verb) -> Vec<u8> {
    if draft.held != [CAPS]
        || !matches!(
            draft.activation,
            Activation::Press(Button::Key(0x41..=0x5a))
        )
    {
        return Vec::new();
    }
    let order = match verb {
        Verb::ClipToggle => b"VMTUXZ",
        Verb::SearchToggle => b"TMUVXZ",
        _ => b"MTUVXZ",
    };
    let mut candidate = draft.clone();
    let mut choices = Vec::with_capacity(2);
    for &letter in order {
        let button = key(letter);
        if draft.activation == Activation::Press(button)
            || bindings.iter().any(|b| occupied(&b.spec, button))
        {
            continue;
        }
        // 只换末键，按录制时的注册规则核对原范围、条件和前缀策略。
        candidate.activation = Activation::Press(button);
        if settings::check_candidate(bindings, &candidate).is_ok() {
            choices.push(letter);
            if choices.len() == 2 {
                break;
            }
        }
    }
    choices
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnitrigger_core::{
        KeyboardMatching, PointerRegion, RetainedPrefix, ScreenEdge, TriggerCondition,
    };

    fn binding(id: u64, letter: u8) -> Binding {
        let mut row = settings::defaults().remove(0);
        row.spec.id = id;
        row.spec.activation = Activation::Press(key(letter));
        row
    }

    #[test]
    fn bounded_preferences_never_suggest_the_current_key_or_an_occupied_fallback() {
        for (verb, letter, expected) in [
            (Verb::FileMenu, b'E', b"MT"),
            (Verb::ClipToggle, b'Q', b"VM"),
            (Verb::SearchToggle, b'F', b"TM"),
            (Verb::FileMenu, b'M', b"TU"),
        ] {
            let existing = binding(1, letter);
            let draft = existing.spec.clone();
            assert_eq!(suggestions(&[existing], &draft, verb), expected);
        }
        let mut rows: Vec<_> = b"MTUVXZ"
            .iter()
            .enumerate()
            .map(|(i, &letter)| binding(i as u64 + 1, letter))
            .collect();
        let draft = binding(0, b'E').spec;
        assert!(suggestions(&rows, &draft, Verb::FileMenu).is_empty());
        rows.truncate(5);
        assert_eq!(suggestions(&rows, &draft, Verb::FileMenu), b"Z");
    }

    #[test]
    fn skip_disabled_scoped_and_longer_prefixes_but_not_unrelated_modifier_chords() {
        let mut named = binding(1, b'M');
        named.spec.process_scope.allow = vec!["editor.exe".into()];
        let mut disabled = binding(2, b'T');
        disabled.enabled = false;
        disabled.spec.activation = Activation::Hold {
            button: key(b'T'),
            duration_ms: 500,
        };
        disabled.spec.pointer_scope.allow = vec!["other.exe".into()];
        let mut longer = binding(3, b'P');
        longer.spec.held = vec![Button::Key(0xa2), key(b'U'), CAPS];
        longer.spec.process_scope.allow = vec!["editor.exe".into()];
        let mut ctrl = binding(4, b'V');
        ctrl.spec.held.push(Button::Key(0xa2));
        let mut draft = binding(0, b'E').spec;
        draft.process_scope.allow = vec!["chrome.exe".into()];
        assert_eq!(
            suggestions(&[named, disabled, longer, ctrl], &draft, Verb::FileMenu),
            b"VX"
        );
    }

    #[test]
    fn retained_prefix_conflicts_respect_the_original_region_and_do_not_rewrite_the_draft() {
        let edge = |edge| {
            TriggerCondition::PointerRegion(PointerRegion::ScreenEdge {
                edge,
                thickness_px: 8,
            })
        };
        let mut layer = binding(1, b'L');
        layer.spec.conditions = vec![edge(ScreenEdge::Left)];
        layer.spec.keyboard.retained_prefix = Some(Box::new(RetainedPrefix {
            key: CAPS,
            capture_scope: Default::default(),
            quiet_ms: 50,
            fast_ms: 50,
            block_with_primary_mouse: false,
        }));
        layer.spec.keyboard.matching = KeyboardMatching::Captured { priority: 0 };
        layer.spec.keyboard.restore_on_tap = true;
        let mut draft = binding(0, b'E').spec;
        assert!(suggestions(std::slice::from_ref(&layer), &draft, Verb::FileMenu).is_empty());
        draft.conditions = vec![edge(ScreenEdge::Right)];
        let before = draft.clone();
        assert_eq!(suggestions(&[layer], &draft, Verb::FileMenu), b"MT");
        assert_eq!(draft, before);
    }

    #[test]
    fn only_a_plain_capslock_letter_press_can_get_alternatives() {
        let mut draft = binding(0, b'E').spec;
        draft.held.push(Button::Key(0xa2));
        assert!(suggestions(&[], &draft, Verb::FileMenu).is_empty());
        draft.held = vec![CAPS];
        draft.activation = Activation::Press(key(b'0'));
        assert!(suggestions(&[], &draft, Verb::FileMenu).is_empty());
        draft.activation = Activation::Hold {
            button: key(b'E'),
            duration_ms: 500,
        };
        assert!(suggestions(&[], &draft, Verb::FileMenu).is_empty());
    }
}
