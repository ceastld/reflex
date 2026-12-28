use super::*;
use crate::{
    reflex_home::direct::tests::{clipboard, plugin, slot, wheel},
    wheel_workspace::position_slots,
    wheels::{WheelActionRef, Wheels},
};

fn source() -> WheelDefinition {
    let mut source = wheel(&clipboard(json!({"dataRoot":"PRIVATE"})));
    position_slots(&mut source.slots);
    source
}

fn trigger(source: &WheelDefinition) -> [settings::Binding; 1] {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: source.id.clone(),
    });
    binding.spec.process_scope = Default::default();
    binding.spec.pointer_scope.allow = vec!["reader.exe".into()];
    [binding]
}

#[test]
fn only_requested_layout_changes_and_review_follows_catalog_order() {
    let mut source = source();
    for process in ["Chrome.EXE", "@desktop"] {
        source.copy_layout_to_application(None, process).unwrap();
    }
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 6);
    assert_eq!(
        routes[0],
        json!({"wheel_route":{
            "wheel":source.id, "process":null, "operation":"replace",
            "action":"clip-toggle", "position":source.slots[0].position
        }})
    );
    assert!(!json!(routes).to_string().contains("PRIVATE"));
    assert_eq!(routes[2]["wheel_route"]["process"], "Chrome.EXE");
    let change = plan(&source, &bindings, &none, &routes[2..3]).unwrap();
    let mut expected = source.clone();
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    assert_eq!(change.before, source);
    assert_eq!(change.after, expected);
    assert_eq!(
        change.rows,
        [Row {
            process: Some("Chrome.EXE".into()),
            label: "剪贴板".into(),
            position: source.slots[0].position.unwrap(),
            added: false,
            verb: Verb::ClipToggle,
        }]
    );

    let reversed = [routes[5].clone(), routes[0].clone()];
    let both = plan(&source, &bindings, &none, &reversed).unwrap();
    assert_eq!(both.rows[0].process, None);
    assert_eq!(both.rows[1].process.as_deref(), Some("@desktop"));
    assert_eq!(both.rows[1].verb, Verb::FileMenu);
    let blocked = ExcludedApplications::new(vec!["chrome".into(), "EXPLORER.EXE".into()]).unwrap();
    assert_eq!(list(&source, &bindings, &blocked), routes[..2]);
    assert!(plan(&source, &bindings, &blocked, &reversed).is_err());
}

#[test]
fn chrome_addition_needs_no_legacy_action_and_does_not_force_a_pair() {
    let mut source = Wheels::default().wheels.remove(0);
    position_slots(&mut source.slots);
    source
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[1]["wheel_route"]["operation"], "add");
    assert_eq!(routes[1]["wheel_route"]["action"], "clip-toggle");
    let change = plan(&source, &bindings, &none, &routes[1..]).unwrap();
    assert!(change.rows[0].added);
    let mut expected = source.clone();
    expected.app_overrides[0].slots.push(WheelSlot {
        label: "剪贴板".into(),
        action: plugin(Verb::ClipToggle),
        scene: None,
        position: Some(change.rows[0].position),
    });
    assert_eq!(change.after, expected);
    assert!(plan(&expected, &bindings, &none, &routes[1..]).is_err());
    assert_eq!(list(&expected, &bindings, &none).len(), 1);
    bindings[0].spec.process_scope.allow = vec!["code.exe".into()];
    assert!(list(&source, &bindings, &none).is_empty());
}

#[test]
fn excludes_implicit_ambiguous_and_shadowed_cells_but_keeps_unrelated_scenes() {
    let mut source = source();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let mut scene = slot("其他", ActionSpec::Notification);
    scene.scene = Some("work".into());
    scene.position = Some(WheelPosition {
        ring: 1,
        sector: 0,
        sectors: 8,
        half_step: true,
    });
    source.slots.push(scene.clone());
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 2);
    assert_eq!(
        plan(&source, &bindings, &none, &routes)
            .unwrap()
            .after
            .slots[2],
        scene
    );
    source.slots[2].label = " 文件菜单 ".into();
    assert_eq!(list(&source, &bindings, &none), routes[..1]);
    source.slots[2].position = source.slots[0].position;
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &routes).is_err());
    source.slots.pop();
    source
        .copy_layout_to_application(None, "reader.exe")
        .unwrap();
    for slot in &mut source.app_overrides[0].slots {
        slot.position = None;
    }
    assert_eq!(list(&source, &bindings, &none), routes);
    source.app_overrides[0].slots[0].action = clipboard(json!({"dataRoot":"other"}));
    assert_eq!(list(&source, &bindings, &none), routes[1..]);
}

#[test]
fn requires_exact_current_entries_and_an_enabled_trigger() {
    let source = source();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    let reject = |changes: &[Value]| assert!(plan(&source, &bindings, &none, changes).is_err());
    reject(&[]);
    reject(&[routes[0].clone(), routes[0].clone()]);
    for (key, value) in [
        ("wheel", json!("other")),
        ("process", json!("chrome.exe")),
        ("action", json!("reopen")),
        ("operation", json!("add")),
        ("args", json!([])),
        ("position", json!({"ring":0})),
    ] {
        let mut edited = routes.clone();
        edited[1]["wheel_route"][key] = value;
        reject(&edited);
    }
    let mut edited = routes.clone();
    edited[0]["extra"] = json!(null);
    reject(&edited);
    let mut edited = routes.clone();
    edited[0]["wheel_route"]
        .as_object_mut()
        .unwrap()
        .remove("process");
    reject(&edited);
    bindings[0].enabled = false;
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &routes).is_err());
    bindings[0].enabled = true;
    bindings[0].action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: "other".into(),
    });
    assert!(list(&source, &bindings, &none).is_empty());
}
