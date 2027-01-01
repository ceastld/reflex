use super::*;
use omnitrigger_core::{Activation as Input, Button, MouseButton};
use omnitrigger_sync::{reconcile, Conflict, ConflictChoice};

fn gesture(id: u64, end: (i32, i32)) -> Binding {
    let mut binding = settings::defaults().remove(0);
    binding.spec.id = id;
    binding.spec.held.clear();
    binding.spec.activation = Input::Gesture {
        button: Button::Mouse(MouseButton::Middle),
        shape: GestureShape::from_polyline(&[(0, 0), end]).unwrap(),
    };
    binding.message = "复制".into();
    binding.action = ActionSpec::SendShortcut(ShortcutAction::new(vec![162, 67]));
    binding
}

fn config(bindings: Vec<Binding>) -> TriggerConfiguration {
    TriggerConfiguration {
        bindings,
        scenes: Default::default(),
        excluded_applications: ExcludedApplications::new(vec!["editor".into()]).unwrap(),
    }
}

fn gestures(
    local: &TriggerConfiguration,
    ids: &mut BTreeMap<u64, Uuid>,
    remote: &WorkspaceData,
) -> WorkspaceData {
    extract(
        Mode::Light,
        local,
        ids,
        &WorkspaceData::default(),
        remote,
        Collection::Gestures,
    )
}

#[test]
fn only_standard_gesture_actions_round_trip() {
    use BuiltInAction::*;
    let mut local = gesture(7, (0, 100));
    for (keys, expected) in [
        (vec![162, 67], Copy),
        (vec![162, 86], Paste),
        (vec![8], Backspace),
    ] {
        local.action = ActionSpec::SendShortcut(ShortcutAction::new(keys));
        let projected = portable(&local, Collection::Gestures).unwrap();
        assert_eq!(projected.action, expected);
        assert_eq!(binding(7, &projected), local);
        assert!(portable(&local, Collection::Basic).is_none());
        assert!(describe(Some(&projected)).contains("中键 + 手势 ↓"));
    }
    for (verb, expected) in [
        (Verb::ClipToggle, ClipToggle),
        (Verb::ClipShow, ClipShow),
        (Verb::SearchToggle, SearchToggle),
        (Verb::FileMenu, FileMenu),
        (Verb::ClipboardMenu, ClipboardMenu),
        (Verb::WindowMenu, WindowMenu),
        (Verb::TextMenu, TextMenu),
        (Verb::SearchClipboard, SearchClipboard),
    ] {
        let mut reference = PluginActionRef::eaclip(verb);
        local.action = ActionSpec::Plugin(reference.clone());
        let projected = portable(&local, Collection::Gestures).unwrap();
        assert_eq!(projected.action, expected);
        assert_eq!(binding(7, &projected), local);
        assert!(action_label(expected).contains(verb.wheel_label()));
        reference.parameters.insert("private".into(), true.into());
        local.action = ActionSpec::Plugin(reference);
        assert!(!is_portable_gesture(&local));
    }
    for key in [vec![163, 67], vec![17, 86], vec![46], vec![162, 65]] {
        local.action = ActionSpec::SendShortcut(ShortcutAction::new(key));
        assert!(!is_portable_gesture(&local));
    }
    let mut delayed = ShortcutAction::new(vec![162, 67]);
    delayed.timing.key_down_delay_ms = 10;
    local.action = ActionSpec::SendShortcut(delayed);
    assert!(!is_portable_gesture(&local));
    local.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::NewNote));
    assert!(!is_portable_gesture(&local));
    local.action = ActionSpec::ShowPanel;
    assert!(is_portable_gesture(&local));
    assert!(portable(&local, Collection::Basic).is_none());
    local.spec.process_scope.allow.push("chrome".into());
    assert!(!is_portable_gesture(&local));
}

#[test]
fn exact_templates_reuse_only_their_own_ids_and_delete_independently() {
    let empty = WorkspaceData::default();
    let first = config(vec![gesture(1, (100, 0)), gesture(2, (0, 100))]);
    let mut source_ids = BTreeMap::new();
    let data = gestures(&first, &mut source_ids, &empty);
    assert_eq!(data.triggers.len(), 2);
    assert!(data.theme.is_none() && data.excluded_applications.is_none());
    let mut other = config(vec![settings::defaults().remove(0), gesture(9, (0, 100))]);
    let mut ids = BTreeMap::new();
    let partial = gestures(&other, &mut ids, &data);
    assert_eq!(ids[&9], source_ids[&2]);
    let merged = reconcile(&empty, &partial, &data, None);
    assert!(merged.conflicts.is_empty());
    let imported = plan(&other, Mode::Dark, &ids, &merged.data, Collection::Gestures).unwrap();
    assert_eq!(imported.theme, Mode::Dark);
    assert_eq!(imported.excluded, other.excluded_applications);
    assert_eq!(imported.bindings[..2], other.bindings);
    assert_eq!(imported.bindings[2], gesture(10, (100, 0)));
    assert_eq!(imported.ids[&10], source_ids[&1]);

    other.bindings = imported.bindings;
    ids = imported.ids;
    assert_eq!(gestures(&other, &mut ids, &data), data);
    let removed = plan(&other, Mode::Light, &ids, &partial, Collection::Gestures).unwrap();
    assert_eq!(removed.bindings, other.bindings[..2]);
    assert_eq!(removed.ids.len(), 1);
    assert_eq!(removed.ids[&9], source_ids[&2]);
    assert!(plan(&other, Mode::Light, &ids, &data, Collection::Basic).is_err());
    let basic = extract(
        Mode::Light,
        &other,
        &mut BTreeMap::new(),
        &empty,
        &empty,
        Collection::Basic,
    );
    assert_eq!(basic.triggers.len(), 1);
    assert!(plan(&other, Mode::Light, &ids, &basic, Collection::Gestures).is_err());
}

#[test]
fn concurrent_first_upload_reassociates_only_uncommitted_ids() {
    let empty = WorkspaceData::default();
    let first = config(vec![gesture(7, (100, 0))]);
    let second = config(vec![gesture(9, (100, 0)), gesture(10, (0, 100))]);
    let mut ids = BTreeMap::new();
    let pending = gestures(&second, &mut ids, &empty);
    let old_copy = ids[&9];
    let other = ids[&10];
    let uploaded = gestures(&first, &mut BTreeMap::new(), &empty);
    let mut confirmed = ids.clone();

    let retry = gestures(&second, &mut ids, &uploaded);
    assert_ne!(ids[&9], old_copy);
    assert_eq!(ids[&10], other);
    let merge = reconcile(&empty, &retry, &uploaded, None);
    assert!(merge.conflicts.is_empty());
    assert_eq!(merge.data.triggers.len(), 2);
    Collection::Gestures.validate(&merge.data).unwrap();

    // 如果旧编号已经进入共同版本，远端删后重建不应改变原有对应关系。
    extract(
        Mode::Light,
        &second,
        &mut confirmed,
        &pending,
        &uploaded,
        Collection::Gestures,
    );
    assert_eq!(confirmed[&9], old_copy);
}

#[test]
fn same_template_different_points_require_explicit_conflict_choice() {
    let empty = WorkspaceData::default();
    let first = config(vec![gesture(7, (1000, 0))]);
    let mut first_ids = BTreeMap::new();
    let remote = gestures(&first, &mut first_ids, &empty);
    let second = config(vec![gesture(19, (1000, 30))]);
    let mut ids = BTreeMap::new();
    let local = gestures(&second, &mut ids, &remote);
    assert_eq!(ids[&19], first_ids[&7]);
    let conflict = reconcile(&empty, &local, &remote, None);
    assert_eq!(conflict.conflicts, [Conflict::Trigger(ids[&19])]);
    let choice = reconcile(&empty, &local, &remote, Some(ConflictChoice::Remote));
    let next = plan(
        &second,
        Mode::Light,
        &ids,
        &choice.data,
        Collection::Gestures,
    )
    .unwrap();
    assert_eq!(next.bindings, [gesture(19, (1000, 0))]);

    // 同形手势改为仅本机动作，不得用云端版本静默覆盖。
    let mut protected = gesture(19, (1000, 30));
    protected.action = ActionSpec::SendShortcut(ShortcutAction::new(vec![46]));
    let current = config(vec![protected]);
    assert!(plan(&current, Mode::Light, &ids, &remote, Collection::Gestures).is_err());
    let deleted = plan(&current, Mode::Light, &ids, &empty, Collection::Gestures).unwrap();
    assert_eq!(deleted.bindings, current.bindings);
}

#[test]
fn ambiguous_templates_never_claim_an_arbitrary_duplicate() {
    // 两个斜线相互独立，水平线分别与它们判为同形。
    let pair = config(vec![gesture(7, (1000, -150)), gesture(8, (1000, 150))]);
    let single = config(vec![gesture(19, (1000, 0))]);
    for (a, b) in [(&pair, &single), (&single, &pair)] {
        let empty = WorkspaceData::default();
        let remote = gestures(a, &mut BTreeMap::new(), &empty);
        Collection::Gestures.validate(&remote).unwrap();
        let local = gestures(b, &mut BTreeMap::new(), &remote);
        Collection::Gestures.validate(&local).unwrap();
        assert!(local
            .triggers
            .keys()
            .all(|key| !remote.triggers.contains_key(key)));
        let merged = reconcile(&empty, &local, &remote, None);
        assert!(Collection::Gestures.validate(&merged.data).is_err());
    }
}

#[test]
#[ignore = "从标准输入读入仅含待验证手势的配置，全程在内存中往返，不连接账号"]
fn offline_gesture_roundtrip_from_stdin() {
    let input = std::io::read_to_string(std::io::stdin()).unwrap();
    let source = config(settings::decode_for_tests(&input));
    assert!(!source.bindings.is_empty());
    let mut ids = BTreeMap::new();
    let data = gestures(&source, &mut ids, &WorkspaceData::default());
    assert_eq!(data.triggers.len(), source.bindings.len());
    let payload = serde_json::to_vec(&data).unwrap();
    let decoded: WorkspaceData = serde_json::from_slice(&payload).unwrap();
    let result = plan(&source, Mode::Light, &ids, &decoded, Collection::Gestures).unwrap();
    assert_eq!(result.ids, ids);
    assert!(source.bindings == result.bindings);
    println!("{} 条手势在传输格式往返后保持一致", result.bindings.len());
}
