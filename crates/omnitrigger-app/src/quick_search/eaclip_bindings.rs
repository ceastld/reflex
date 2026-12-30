//! 快搜只展示按键和适用状态，不保存绑定标题、应用名称或动作参数。
use crate::{eaclip::Verb, settings::Binding, ActionSpec};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct BindingHints(BTreeMap<&'static str, String>);

// 启用的局部组合优先于停用的全局组合。同级保留配置中的第一条。
fn priority(binding: &Binding) -> (bool, bool) {
    let spec = &binding.spec;
    let global = spec.conditions.is_empty()
        && spec.process_scope.is_global()
        && spec.pointer_scope.is_global()
        && binding.context.scene.is_none();
    (binding.enabled, global)
}

impl BindingHints {
    pub(super) fn new(bindings: &[Binding]) -> Self {
        let mut groups = BTreeMap::new();
        for binding in bindings {
            let ActionSpec::Plugin(reference) = &binding.action else {
                continue;
            };
            let Some(verb) = Verb::from_reference(reference) else {
                continue;
            };
            let (best, count) = groups.entry(verb.id()).or_insert((binding, 0usize));
            *count += 1;
            if priority(binding) > priority(best) {
                *best = binding;
            }
        }

        let mut hints = Self::default();
        for (id, (best, count)) in groups {
            let mut text = omnitrigger_windows::format_trigger(&best.spec).replace(" + ", "+");
            let (enabled, global) = priority(best);
            if !enabled {
                text.push_str(" · 已停用");
            }
            if !global {
                text.push_str(" · 有条件");
            }
            if count > 1 {
                text = format!("{text} · 共 {count} 条");
            }
            hints.0.insert(id, text);
        }
        hints
    }

    pub(super) fn label(&self, verb: Verb) -> Option<&str> {
        self.0.get(verb.id()).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eaclip, plugins::PluginActionRef, scenes, settings};
    use omnitrigger_core::{Activation, Button};

    fn binding(verb: Verb, key: u8) -> Binding {
        let mut binding = settings::defaults().remove(0);
        binding.spec.id = u64::from(key);
        binding.spec.activation = Activation::Press(Button::Key(u16::from(key)));
        binding.message = "私有名称".into();
        binding.action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
        binding
    }

    #[test]
    fn every_direct_action_has_its_own_hint() {
        let verbs = eaclip::HISTORY_VERBS.into_iter().chain(eaclip::WHEEL_VERBS);
        let bindings: Vec<_> = verbs
            .clone()
            .zip(b'A'..=b'Z')
            .map(|(v, k)| binding(v, k))
            .collect();
        let hints = BindingHints::new(&bindings);
        assert_eq!(hints.0.len(), 21);
        for (verb, key) in verbs.zip('A'..='Z') {
            let expected = format!("CapsLock+{key}");
            assert_eq!(hints.label(verb), Some(expected.as_str()));
        }
    }

    #[test]
    fn enabled_then_global_then_original_order_determine_the_displayed_trigger() {
        let verb = Verb::ClipToggle;
        let mut disabled = binding(verb, b'D');
        disabled.enabled = false;
        let mut scoped = binding(verb, b'S');
        scoped.spec.pointer_scope.allow = vec!["private.exe".into()];
        let bindings = [disabled, scoped, binding(verb, b'Q'), binding(verb, b'A')];
        let hints = |n: usize| BindingHints::new(&bindings[..n]);
        assert_eq!(hints(0).label(verb), None);
        assert_eq!(hints(1).label(verb), Some("CapsLock+D · 已停用"));
        assert_eq!(hints(2).label(verb), Some("CapsLock+S · 有条件 · 共 2 条"));
        assert_eq!(hints(4).label(verb), Some("CapsLock+Q · 共 4 条"));
    }

    #[test]
    fn disabled_only_keeps_the_global_mouse_trigger_and_counts_all_bindings() {
        let verb = Verb::SearchClipboard;
        let mut scoped = binding(verb, b'F');
        scoped.enabled = false;
        scoped.spec.process_scope.allow = vec!["private.exe".into()];
        let mut mouse = binding(verb, b'M');
        mouse.enabled = false;
        mouse.spec = settings::defaults().remove(1).spec;
        let hints = BindingHints::new(&[scoped, mouse]);
        assert_eq!(
            hints.label(verb),
            Some("鼠标侧键 1+滚轮上滚 · 已停用 · 共 2 条")
        );
    }

    #[test]
    fn conditions_application_filters_and_scene_references_are_marked_without_names() {
        let verb = Verb::FileMenu;
        let mut app = binding(verb, b'F');
        app.spec.process_scope.deny = vec!["private.exe".into()];
        let mut region = binding(verb, b'F');
        region.spec.conditions = crate::presets::PRESETS[0].spec(0).conditions;
        let mut scene = binding(verb, b'F');
        let definitions = BTreeMap::from([("private".into(), scenes::SceneDto::default())]);
        let compiled = scenes::compile(&definitions, &Default::default()).unwrap();
        scene.context = scene
            .context
            .with_scene(&mut scene.spec, Some("private".into()), &compiled)
            .unwrap();
        for limited in [app, region, scene] {
            assert_eq!(
                BindingHints::new(&[limited]).label(verb),
                Some("CapsLock+F · 有条件")
            );
        }
    }

    #[test]
    fn same_names_and_modified_plugin_references_never_contribute_to_hints() {
        let verb = Verb::FileMenu;
        let mut command = binding(verb, b'A');
        command.message = verb.wheel_label().into();
        command.action = ActionSpec::Command(crate::execution::CommandAction {
            program: "private.exe".into(),
            args: vec!["private".into()],
            working_directory: None,
        });
        let mut other = PluginActionRef::eaclip(verb);
        other.plugin_id = "other".into();
        let mut old = PluginActionRef::eaclip(verb);
        old.action_version += 1;
        let mut customized = PluginActionRef::eaclip(verb);
        customized
            .parameters
            .insert("text".into(), "private".into());
        let mut bindings = vec![command];
        for reference in [other, old, customized] {
            let mut row = binding(verb, b'X');
            row.action = ActionSpec::Plugin(reference);
            bindings.push(row);
        }
        assert_eq!(BindingHints::new(&bindings), BindingHints::default());
        bindings.push(binding(verb, b'F'));
        assert_eq!(BindingHints::new(&bindings).label(verb), Some("CapsLock+F"));
    }
}
