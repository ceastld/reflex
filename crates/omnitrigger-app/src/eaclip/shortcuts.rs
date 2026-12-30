use super::{Verb, ID};
use crate::settings::{self, ActionSpec, Binding};
use omnitrigger_core::{Activation, Button, KeyboardMatching, KeyboardPolicy, TriggerSpec};

fn shortcut(verb: Verb, id: u64) -> Option<(&'static str, TriggerSpec)> {
    let (label, held, key, matching) = match verb {
        Verb::FileMenu => (
            "CapsLock+M",
            vec![Button::Key(20)],
            77,
            KeyboardMatching::Exact,
        ),
        Verb::ClipToggle => (
            "Ctrl+Shift+Q",
            vec![Button::Key(17), Button::Key(16)],
            81,
            KeyboardMatching::ObservedModifiers,
        ),
        _ => return None,
    };
    let spec = TriggerSpec {
        id,
        held,
        activation: Activation::Press(Button::Key(key)),
        keyboard: KeyboardPolicy {
            matching,
            ..Default::default()
        },
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: Default::default(),
        wheel: Default::default(),
    };
    Some((label, spec))
}

pub(crate) fn preset(verb: Verb, id: u64) -> Option<TriggerSpec> {
    shortcut(verb, id).map(|(_, spec)| spec)
}

pub(crate) fn suggestion(verb: Verb, bindings: &[Binding]) -> Option<&'static str> {
    let (label, spec) = shortcut(verb, settings::next_id(bindings))?;
    for binding in bindings {
        // 停用或等待修复的旧版本绑定也属于用户已经配置过的动作。
        if matches!(&binding.action, ActionSpec::Plugin(r)
            if r.plugin_id == ID && r.action_id == verb.id())
        {
            return None;
        }
        // 注册允许专属规则覆盖全局。推荐键在任何应用里都不能落到已有动作上。
        let existing = &binding.spec;
        if existing.shadows_fallback(&spec) {
            return None;
        }
        // 长按和按下也会争用同一个末键。
        if matches!(existing.activation, Activation::Hold { button, .. }
            if spec.activation == Activation::Press(button))
            && existing.shadows_fallback(&TriggerSpec {
                activation: existing.activation,
                ..spec.clone()
            })
        {
            return None;
        }
    }
    settings::check_candidate(bindings, &spec).ok()?;
    Some(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::PluginActionRef;

    #[test]
    fn only_the_two_existing_presets_are_suggested_alongside_other_chords() {
        let mut bindings = settings::defaults();
        bindings[0].spec.activation = Activation::Press(Button::Key(0x51)); // CapsLock+Q
        let menu = preset(Verb::FileMenu, 42).unwrap();
        assert_eq!(menu.id, 42);
        assert_eq!(menu.held, [Button::Key(20)]);
        assert_eq!(menu.activation, Activation::Press(Button::Key(77)));
        assert_eq!(menu.keyboard.matching, KeyboardMatching::Exact);
        assert_eq!(suggestion(Verb::FileMenu, &bindings), Some("CapsLock+M"));

        let history = preset(Verb::ClipToggle, 43).unwrap();
        assert_eq!(history.id, 43);
        assert_eq!(history.held, [Button::Key(17), Button::Key(16)]);
        assert_eq!(history.activation, Activation::Press(Button::Key(81)));
        assert_eq!(
            history.keyboard.matching,
            KeyboardMatching::ObservedModifiers
        );
        assert_eq!(
            suggestion(Verb::ClipToggle, &bindings),
            Some("Ctrl+Shift+Q")
        );
        for verb in [Verb::ClipShow, Verb::ClipboardMenu, Verb::SearchToggle] {
            assert!(preset(verb, 42).is_none());
            assert_eq!(suggestion(verb, &bindings), None);
        }
    }

    #[test]
    fn even_a_disabled_or_outdated_binding_on_another_key_reserves_its_action() {
        for verb in [Verb::FileMenu, Verb::ClipToggle] {
            let mut binding = settings::defaults().remove(0);
            let mut reference = PluginActionRef::eaclip(verb);
            binding.action = ActionSpec::Plugin(reference.clone());
            assert_eq!(suggestion(verb, std::slice::from_ref(&binding)), None);
            binding.enabled = false;
            reference.action_version += 1;
            binding.action = ActionSpec::Plugin(reference);
            assert_eq!(suggestion(verb, &[binding]), None);
        }
    }

    #[test]
    fn existing_global_and_scoped_actions_reserve_the_same_input() {
        for verb in [Verb::FileMenu, Verb::ClipToggle] {
            let mut old = settings::defaults().remove(0);
            old.spec = preset(verb, 1).unwrap();
            old.spec.held.reverse();
            assert_eq!(suggestion(verb, std::slice::from_ref(&old)), None);
            old.spec.process_scope.allow.push("chrome.exe".into());
            let bindings = std::slice::from_ref(&old);
            assert!(settings::check_candidate(bindings, &preset(verb, 2).unwrap()).is_ok());
            assert_eq!(suggestion(verb, bindings), None);
            old.enabled = false;
            assert_eq!(suggestion(verb, &[old]), None);
        }
        let mut old = settings::defaults().remove(0);
        old.spec.pointer_scope.allow.push("explorer.exe".into());
        old.spec.activation = Activation::Hold {
            button: Button::Key(77),
            duration_ms: 300,
        };
        assert_eq!(suggestion(Verb::FileMenu, &[old]), None);
    }

    #[test]
    fn registration_conflicts_and_exhausted_ids_suppress_the_suggestion() {
        let mut old = settings::defaults().remove(0);
        old.spec.held = vec![Button::Key(0xa2)]; // 占用了左 Ctrl 的按下。
        assert_eq!(
            suggestion(Verb::ClipToggle, std::slice::from_ref(&old)),
            None
        );
        old.spec.id = u64::MAX - 1;
        assert_eq!(
            suggestion(Verb::FileMenu, std::slice::from_ref(&old)),
            Some("CapsLock+M")
        );
        old.spec.id = u64::MAX;
        assert_eq!(suggestion(Verb::FileMenu, &[old]), None);
    }
}
