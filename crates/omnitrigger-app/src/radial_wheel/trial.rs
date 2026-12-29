//! 只允许本次已勾选且解析为 EaClip 的格子。可用性刷新不能放开其他格子。
use super::WheelDefinition;
use crate::{eaclip::Verb, ActionSpec};

pub(super) struct Trial {
    enabled: Vec<bool>,
}

impl Trial {
    pub(super) fn new(definition: &WheelDefinition, mut enabled: Vec<bool>) -> Self {
        if enabled.len() != definition.slots.len() {
            enabled.clear();
        }
        for (allowed, slot) in enabled.iter_mut().zip(&definition.slots) {
            *allowed &= matches!(&slot.action, ActionSpec::Plugin(reference)
                if Verb::from_reference(reference).is_some_and(|verb| verb != Verb::CollectCopy));
        }
        Self { enabled }
    }

    pub(super) fn restrict(&self, states: &mut [Option<String>]) {
        for (i, state) in states.iter_mut().enumerate() {
            if self.enabled.get(i) != Some(&true) && state.is_none() {
                *state = Some("此格不在本次试用范围内。".into());
            }
        }
    }
}

pub(super) fn hint(dragging: bool, status: Option<&str>) -> String {
    match (dragging, status) {
        (true, Some(reason)) => format!("试用 · 松手不执行 · {reason}"),
        (true, None) => "试用 · 松手不执行，松手后请点击试用格 · 回到起点取消".into(),
        (false, Some(reason)) => format!("试用 · {reason}"),
        (false, None) => {
            "试用一次 · 点击、1–8 或方向键 + Enter 执行已勾选的 EaClip 动作 · Esc 取消".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{plugins::PluginActionRef, wheels::WheelSlot};

    #[test]
    fn trial_only_allows_selected_canonical_eaclip_actions_without_copying() {
        let mut wheel = crate::wheels::Wheels::default().wheels.remove(0);
        let plugin = |verb| ActionSpec::Plugin(PluginActionRef::eaclip(verb));
        let mut changed = PluginActionRef::eaclip(Verb::ClipToggle);
        changed.action_version += 1;
        wheel.slots = [
            plugin(Verb::ClipToggle),
            plugin(Verb::CollectSelection),
            plugin(Verb::FileMenu),
            plugin(Verb::CollectCopy),
            ActionSpec::Plugin(changed),
            ActionSpec::EditWheel {},
        ]
        .map(|action| WheelSlot {
            label: "同名".into(),
            position: None,
            scene: None,
            action,
        })
        .into();
        let mask = Trial::new(&wheel, vec![true, true, false, true, true, true]);
        let mut states = vec![None; 6];
        states[1] = Some("繁忙".into());
        mask.restrict(&mut states);
        assert!(states[0].is_none());
        assert_eq!(states[1].as_deref(), Some("繁忙"));
        assert!(states[2..].iter().all(Option::is_some));
        for size in [0, 5, 7] {
            let mut states = vec![None; 6];
            Trial::new(&wheel, vec![true; size]).restrict(&mut states);
            assert!(states.iter().all(Option::is_some));
        }
    }

    #[test]
    fn trial_drag_always_warns_that_releasing_does_not_execute() {
        for status in [None, Some("未选")] {
            let text = hint(true, status);
            assert!(text.contains("试用") && text.contains("松手不执行"));
            assert!(hint(false, status).contains("试用"));
        }
    }
}
