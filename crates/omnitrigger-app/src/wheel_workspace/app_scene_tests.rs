use super::*;
use crate::wheel_scenes::{check_wheel, resolve_for_target, TargetContext};
use omnitrigger_core::WindowRole;

fn fixture() -> (WheelDefinition, CompiledScenes, WheelScope) {
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "web": {"process_scope": {"allow": ["chrome", "msedge"]}},
            "edit": {"process_scope": {"allow": ["notepad"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let slot = |sector, scene: Option<&str>| WheelSlot {
        label: "同名".into(),
        action: ActionSpec::Notification,
        position: Some(WheelPosition {
            ring: 0,
            sector,
            sectors: 8,
            half_step: false,
        }),
        scene: scene.map(str::to_owned),
    };
    // 三个布局同名同方位。web 视图里只剩原序号 2 的格子。
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        slot(2, Some("edit")),
        slot(2, Some("web")),
        slot(5, Some("edit")),
        slot(2, None),
    ];
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    wheel
        .copy_layout_to_application(None, "msedge.exe")
        .unwrap();
    wheel.validate().unwrap();
    check_wheel(&wheel, &scenes).unwrap();
    let scope = WheelScope::AppScene {
        process: "Chrome.EXE".into(),
        name: "web".into(),
    };
    (wheel, scenes, scope)
}

#[test]
fn locating_and_editing_an_app_scene_preserves_source_order_and_other_layouts() {
    let (mut wheel, scenes, expected_scope) = fixture();
    let key = WheelSlotKey::new(&wheel, Some("chrome.exe"), 1);
    let (scope, cell) = wheel_slot_view_location(&wheel, &key, "同名", &scenes).unwrap();
    assert_eq!(scope, Some(expected_scope));
    assert_eq!(cell, (0, 2));
    let mut expected = wheel.clone();
    let mut view = scope_view(&wheel, scope.as_ref(), &scenes);
    let index = slot_at(&view, cell.0, cell.1).unwrap();
    assert_eq!(
        editor_slot_key(&wheel, scope.as_ref(), &view.slots[index]),
        Some(key)
    );
    view.slots[index].label = "新名称".into();
    store_view(&mut wheel, scope.as_ref(), view, &scenes).unwrap();
    expected.app_overrides[0].slots[1].label = "新名称".into();
    assert_eq!(wheel, expected);

    let mut view = scope_view(&wheel, scope.as_ref(), &scenes);
    put_action(&mut view, cell, "快搜".into(), ActionSpec::ShowSearch).unwrap();
    store_view(&mut wheel, scope.as_ref(), view, &scenes).unwrap();
    expected.app_overrides[0].slots[1].label = "快搜".into();
    expected.app_overrides[0].slots[1].action = ActionSpec::ShowSearch;
    assert_eq!(wheel, expected);
    for (process, action) in [
        ("chrome.exe", ActionSpec::ShowSearch),
        ("msedge.exe", ActionSpec::Notification),
    ] {
        let target = TargetContext {
            process: Some(process),
            role: WindowRole::Application,
        };
        let (visible, keys) = resolve_for_target(&wheel, &scenes, Some(process), target);
        assert_eq!(keys, [WheelSlotKey::new(&wheel, Some(process), 1)]);
        assert_eq!(visible.slots[0].action, action);
    }
}

#[test]
fn removing_the_only_visible_app_scene_cell_reveals_the_app_default() {
    let (mut wheel, scenes, scope) = fixture();
    wheel.app_overrides[0].slots[3].label = "应用普通格".into();
    let mut expected = wheel.clone();
    expected.app_overrides[0].slots.remove(1);
    let mut view = scope_view(&wheel, Some(&scope), &scenes);
    assert_eq!(view.slots.len(), 1);
    remove_at(&mut view, (0, 2)).unwrap();
    store_view(&mut wheel, Some(&scope), view, &scenes).unwrap();
    assert_eq!(wheel, expected);
    let mut view = scope_view(&wheel, Some(&scope), &scenes);
    assert_eq!(view.slots, wheel.app_overrides[0].slots[2..]);
    assert!(remove_at(&mut view, (0, 2)).is_err());
}

#[test]
fn stale_app_scene_view_cannot_write_to_another_layout() {
    let (mut wheel, scenes, scope) = fixture();
    let mut view = scope_view(&wheel, Some(&scope), &scenes);
    view.slots[0].label = "失效改动".into();
    wheel.remove_application_layout("chrome.exe").unwrap();
    let before = wheel.clone();
    assert!(store_view(&mut wheel, Some(&scope), view, &scenes).is_err());
    assert_eq!(wheel, before);
}

#[test]
fn application_context_narrows_a_multi_browser_scene() {
    let (mut wheel, _, scope) = fixture();
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "web": {"process_scope": {"allow": ["chrome", "msedge"]}},
            "edit": {"process_scope": {"allow": ["notepad"]}},
            "chrome": {"process_scope": {"allow": ["chrome"]}},
            "taskbar": {"process_scope": {"identity":"shell_context","allow":["taskbar"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    for app in &mut wheel.app_overrides {
        app.slots[2].scene = Some("chrome".into());
    }
    check_wheel(&wheel, &scenes).unwrap();
    let view = scope_view(&wheel, Some(&scope), &scenes);
    assert_eq!(
        view.slots[slot_at(&view, 0, 5).unwrap()].scene.as_deref(),
        Some("chrome")
    );
    let edge = WheelScope::AppScene {
        process: "msedge.exe".into(),
        name: "web".into(),
    };
    assert!(slot_at(&scope_view(&wheel, Some(&edge), &scenes), 0, 5).is_none());
    assert!(application_scene_matches(
        &scenes,
        "Explorer.exe",
        "taskbar"
    ));
    assert!(!application_scene_matches(&scenes, "@desktop", "taskbar"));
}
