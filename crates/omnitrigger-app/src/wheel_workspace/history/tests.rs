use super::*;
use crate::{
    execution::CommandAction,
    wheels::{WheelPosition, Wheels},
};
use serde_json::json;

fn scenes(definitions: serde_json::Value) -> CompiledScenes {
    crate::scenes::compile(
        &serde_json::from_value(definitions).unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap()
}

fn command_wheel() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    let slot = WheelSlot {
        label: "原来的名称".into(),
        action: ActionSpec::Command(CommandAction {
            program: "example.exe".into(),
            args: vec!["--profile".into(), "other".into()],
            working_directory: Some("work".into()),
        }),
        position: Some(WheelPosition {
            ring: 1,
            sector: 3,
            sectors: 8,
            half_step: true,
        }),
        scene: None,
    };
    // 场景格与普通格同名、同方位、同命令，且排在它前面。
    wheel.slots = vec![
        WheelSlot {
            scene: Some("work".into()),
            ..slot.clone()
        },
        slot,
    ];
    wheel
        .copy_layout_to_application(None, "Chrome.exe")
        .unwrap();
    wheel.validate().unwrap();
    wheel
}

#[test]
fn only_the_reviewed_command_changes_in_place() {
    let scenes = scenes(json!({"work": {"process_scope": {"allow": ["chrome"]}}}));
    for scope in [
        None,
        Some(WheelScope::App("Chrome.exe".into())),
        Some(WheelScope::Scene("work".into())),
        Some(WheelScope::AppScene {
            process: "Chrome.exe".into(),
            name: "work".into(),
        }),
    ] {
        let mut wheel = command_wheel();
        let source = scope_view(&wheel, scope.as_ref(), &scenes).slots.remove(0);
        let change = Change::new(&wheel, scope.clone(), source, Verb::ClipToggle, false);
        assert!(!change.inherited());
        assert_eq!((change.others.len(), change.count()), (3, 1));
        let mut expected = wheel.clone();
        let target = match &scope {
            None => &mut expected.slots[1],
            Some(WheelScope::App(_)) => &mut expected.app_overrides[0].slots[1],
            Some(WheelScope::Scene(_)) => &mut expected.slots[0],
            Some(WheelScope::AppScene { .. }) => &mut expected.app_overrides[0].slots[0],
        };
        target.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
        change
            .apply(&mut wheel, scope.as_ref(), Some((1, 3)), &scenes, false)
            .unwrap();
        assert_eq!(wheel, expected);
    }
}

#[test]
fn app_scene_and_same_named_ordinary_cell_are_separate_history_choices() {
    let scenes = scenes(json!({"work": {"process_scope": {"allow": ["chrome"]}}}));
    let mut wheel = command_wheel();
    let scope = WheelScope::AppScene {
        process: "Chrome.exe".into(),
        name: "work".into(),
    };
    let source = wheel.app_overrides[0].slots[0].clone();
    let mut change = Change::new(&wheel, Some(scope.clone()), source, Verb::ClipToggle, false);
    let key = |index| WheelSlotKey::new(&wheel, Some("Chrome.exe"), index);
    assert_eq!(change.selected_keys().collect::<Vec<_>>(), [key(0)]);
    // 前两项属于通用布局，最后一项才是 Chrome 的同方位普通格。
    change.toggle(2);
    assert_eq!(change.selected_keys().collect::<Vec<_>>(), [key(0), key(1)]);
    let mut expected = wheel.clone();
    for stale in [
        WheelScope::App("Chrome.exe".into()),
        WheelScope::Scene("work".into()),
    ] {
        assert!(change
            .apply(&mut wheel, Some(&stale), Some((1, 3)), &scenes, false)
            .is_err());
        assert_eq!(wheel, expected);
    }
    for slot in &mut expected.app_overrides[0].slots {
        slot.action = change.action();
    }
    change
        .apply(&mut wheel, Some(&scope), Some((1, 3)), &scenes, false)
        .unwrap();
    assert_eq!(wheel, expected);
}

#[test]
fn inherited_app_cells_create_only_an_override_in_the_reviewed_application_scene() {
    let scenes = scenes(json!({
        "work": {"process_scope": {"allow": ["chrome", "code"]}},
        "window": {"process_scope": {"identity": "shell_context", "deny": ["desktop"]}}
    }));
    let mut original = command_wheel();
    let slots = &mut original.app_overrides[0].slots;
    slots[1].position.as_mut().unwrap().sector = 4;
    let mut broad = slots[1].clone();
    broad.scene = Some("window".into());
    broad.position.as_mut().unwrap().sector = 5;
    slots.push(broad);
    original
        .copy_layout_to_application(Some("Chrome.exe"), "code.exe")
        .unwrap();
    crate::wheel_scenes::check_wheel(&original, &scenes).unwrap();
    let scope = WheelScope::AppScene {
        process: "Chrome.exe".into(),
        name: "work".into(),
    };
    // 分别沿用应用普通格、同应用内更宽的场景格，均不改动已有格子及其顺序。
    for source in &original.app_overrides[0].slots[1..] {
        let mut wheel = original.clone();
        let mut change = Change::new(
            &wheel,
            Some(scope.clone()),
            source.clone(),
            Verb::SearchToggle,
            false,
        );
        assert!(change.inherited() && change.others.is_empty());
        change.select_all(true);
        assert_eq!(change.count(), 1);
        assert!(change.selected_keys().next().is_none());
        let mut expected = original.clone();
        expected.app_overrides[0].slots.push(WheelSlot {
            scene: Some("work".into()),
            action: change.action(),
            ..source.clone()
        });
        let p = source.position.unwrap();
        change
            .apply(
                &mut wheel,
                Some(&scope),
                Some((p.ring, p.sector)),
                &scenes,
                false,
            )
            .unwrap();
        assert_eq!(wheel, expected);
        crate::wheel_scenes::check_wheel(&wheel, &scenes).unwrap();
    }
}

#[test]
fn optional_commands_match_arguments_and_directory_but_not_labels() {
    let scenes = scenes(json!({"work": {"process_scope": {"allow": ["chrome"]}}}));
    let mut wheel = command_wheel();
    for sector in 4..=6 {
        let mut extra = wheel.slots[1].clone();
        extra.position.as_mut().unwrap().sector = sector;
        let ActionSpec::Command(command) = &mut extra.action else {
            unreachable!()
        };
        match sector {
            4 => command.args[1] = "different".into(),
            5 => extra.label = "另一个名称".into(),
            _ => command.working_directory = None,
        }
        wheel.slots.push(extra);
    }
    wheel.validate().unwrap();
    let mut change = Change::new(
        &wheel,
        None,
        wheel.slots[1].clone(),
        Verb::SearchToggle,
        false,
    );
    // 可选顺序为通用布局的场景格、异名格，再到应用中的隐藏场景格和可见格。
    assert_eq!((change.others.len(), change.count()), (4, 1));
    let check = |change: &Change, expected: &WheelDefinition| {
        let mut actual = wheel.clone();
        change
            .apply(&mut actual, None, Some((1, 3)), &scenes, false)
            .unwrap();
        assert_eq!(&actual, expected);
    };
    let replacement = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchToggle));
    let mut primary = wheel.clone();
    primary.slots[1].action = replacement.clone();
    check(&change, &primary);
    change.toggle(change.others.len());
    assert_eq!(change.count(), 1);
    change.toggle(1);
    let mut expected = primary.clone();
    expected.slots[3].action = replacement.clone();
    check(&change, &expected);
    change.toggle(2);
    assert_eq!(change.count(), 3);
    expected.app_overrides[0].slots[0].action = replacement.clone();
    check(&change, &expected);
    change.toggle(2);
    assert_eq!(change.count(), 2);
    change.select_all(true);
    assert_eq!(change.count(), 5);
    expected.slots[0].action = replacement.clone();
    expected.app_overrides[0].slots[1].action = replacement;
    check(&change, &expected);

    let mut stale = wheel.clone();
    stale.app_overrides[0].slots[0].label.push('甲');
    let before = stale.clone();
    assert!(change
        .apply(&mut stale, None, Some((1, 3)), &scenes, false)
        .is_err());
    assert_eq!(stale, before);
    change.select_all(false);
    assert_eq!(change.count(), 1);
    check(&change, &primary);
}

#[test]
fn replacing_a_broader_scenes_command_creates_only_a_narrower_override() {
    let scenes = scenes(json!({
        "work": {"process_scope": {"identity": "shell_context", "deny": ["desktop"]}},
        "browser": {"process_scope": {"allow": ["chrome"]}}
    }));
    let mut wheel = command_wheel();
    wheel.app_overrides.clear();
    wheel.slots[1].position.as_mut().unwrap().sector = 4;
    crate::wheel_scenes::check_wheel(&wheel, &scenes).unwrap();
    let scope = WheelScope::Scene("browser".into());
    let mut change = Change::new(
        &wheel,
        Some(scope.clone()),
        wheel.slots[0].clone(),
        Verb::SearchToggle,
        false,
    );
    assert!(change.inherited());
    assert!(change.others.is_empty());
    change.select_all(true);
    assert_eq!(change.count(), 1);
    let mut expected = wheel.clone();
    expected.slots.push(WheelSlot {
        scene: Some("browser".into()),
        action: ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchToggle)),
        ..change.source.clone()
    });
    change
        .apply(&mut wheel, Some(&scope), Some((1, 3)), &scenes, false)
        .unwrap();
    assert_eq!(wheel, expected);
    crate::wheel_scenes::check_wheel(&wheel, &scenes).unwrap();
}

#[test]
fn package_changes_recheck_input_scope_cell_and_profile_and_keep_implicit_positions() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots[2].action = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
        package_id: "example.history".into(),
        action_id: "show".into(),
        action_version: 1,
        input: json!({"profile":"other"}),
    });
    wheel.slots[0].action = wheel.slots[2].action.clone();
    wheel.slots[1] = wheel.slots[2].clone();
    let ActionSpec::Invoke(other) = &mut wheel.slots[1].action else {
        unreachable!()
    };
    other.input["profile"] = "different".into();
    let scenes = CompiledScenes::default();
    let source = scope_view(&wheel, None, &scenes).slots.remove(2);
    let mut change = Change::new(&wheel, None, source, Verb::SearchToggle, true);
    assert_eq!((change.others.len(), change.count()), (1, 1));
    change.toggle(0);
    assert_eq!(change.count(), 2);
    let cell = Some((0, 2));
    let reject = |original: &WheelDefinition, scope: Option<&WheelScope>, at, test_data| {
        let mut candidate = original.clone();
        assert!(change
            .apply(&mut candidate, scope, at, &scenes, test_data)
            .is_err());
        assert_eq!(&candidate, original);
    };
    reject(&wheel, None, None, true);
    reject(&wheel, None, Some((0, 1)), true);
    reject(&wheel, Some(&WheelScope::Scene("work".into())), cell, true);
    reject(&wheel, None, cell, false);
    let mut stale = wheel.clone();
    let ActionSpec::Invoke(call) = &mut stale.slots[2].action else {
        unreachable!()
    };
    call.input["profile"] = "new".into();
    reject(&stale, None, cell, true);
    let mut expected = wheel.clone();
    expected.slots[2].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchToggle));
    expected.slots[0].action = expected.slots[2].action.clone();
    change.apply(&mut wheel, None, cell, &scenes, true).unwrap();
    assert_eq!(wheel, expected);
}
