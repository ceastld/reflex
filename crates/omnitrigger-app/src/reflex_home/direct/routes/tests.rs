use super::*;
use crate::{
    reflex_home::direct::tests::{clipboard, menu, plugin, slot, wheel},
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
            route: Route::EaClip(Verb::ClipToggle),
        }]
    );

    let reversed = [routes[5].clone(), routes[0].clone()];
    let both = plan(&source, &bindings, &none, &reversed).unwrap();
    assert_eq!(both.rows[0].process, None);
    assert_eq!(both.rows[1].process.as_deref(), Some("@desktop"));
    assert_eq!(both.rows[1].route, Route::EaClip(Verb::FileMenu));
    let blocked = ExcludedApplications::new(vec!["chrome".into(), "EXPLORER.EXE".into()]).unwrap();
    assert_eq!(list(&source, &bindings, &blocked), routes[..2]);
    assert!(plan(&source, &bindings, &blocked, &reversed).is_err());
}

fn legacy(label: &str, id: u8) -> WheelSlot {
    let mut entry = menu();
    entry.command.args[0] = format!("quicker:runaction:12345678-1234-4abc-8def-0123456789{id:02x}");
    slot(label, ActionSpec::External(entry))
}

fn common() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        legacy("搜索选中", 1),
        legacy("打开网页", 2),
        legacy("书签菜单", 3),
        legacy("选中收藏", 4),
        legacy("网页收藏", 5),
    ];
    position_slots(&mut wheel.slots);
    wheel
}

#[test]
fn selected_common_routes_keep_layout_and_use_exact_target_actions() {
    let mut source = common();
    source
        .copy_layout_to_application(None, "Reader.EXE")
        .unwrap();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 6);
    for (entry, action) in
        routes[3..]
            .iter()
            .zip(["search-google-hk-128", "open-links", "bookmarks"])
    {
        assert_eq!(entry["wheel_route"]["action"], action);
        assert_eq!(entry["wheel_route"]["operation"], "replace");
        assert_eq!(entry["wheel_route"]["process"], "Reader.EXE");
    }
    let change = plan(&source, &bindings, &none, &routes[3..]).unwrap();
    let mut expected = source.clone();
    let slots = &mut expected.app_overrides[0].slots;
    slots[0].action = ActionSpec::Selection(SelectionAction::SearchPrefixOrOpenFile {
        url: "https://www.google.com.hk/search?q=%s".into(),
    });
    slots[1].action = ActionSpec::Selection(SelectionAction::OpenLinks {});
    slots[2].action = plugin(Verb::Bookmarks);
    assert_eq!(change.after, expected);
    assert_eq!(change.rows[0].route, Route::SearchPrefix);
    assert_eq!(change.rows[1].route, Route::OpenLinks);
    assert_eq!(change.rows[2].route, Route::EaClip(Verb::Bookmarks));
    assert_eq!(list(&expected, &bindings, &none), routes[..3]);
    let blocked = ExcludedApplications::new(vec!["reader".into()]).unwrap();
    assert_eq!(list(&source, &bindings, &blocked), routes[..3]);
    assert!(plan(&source, &bindings, &blocked, &routes).is_err());
}

#[test]
fn common_routes_exclude_aliases_conflicting_sources_and_shadowed_slots() {
    let mut source = common();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    source.copy_layout_to_application(None, "@desktop").unwrap();
    let slots = &mut source.app_overrides[0].slots;
    slots[0].label = "另一个用途".into();
    slots[1].action = legacy("打开网页", 8).action;
    slots[2].label = "场景动作".into();
    slots[2].scene = Some("work".into());
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &routes).is_err());

    source.app_overrides.clear();
    let mut scene = slot(" 打开网页 ", ActionSpec::Notification);
    scene.scene = Some("work".into());
    scene.position = source.slots[0].position;
    source.slots.push(scene);
    assert_eq!(list(&source, &bindings, &none), routes[2..]);
    source.slots[2].scene = Some("work".into());
    assert!(list(&source, &bindings, &none).is_empty());
}

#[test]
fn common_and_history_routes_mix_without_inventing_new_chrome_actions() {
    let mut source = common();
    source
        .copy_layout_to_application(None, "chrome.exe")
        .unwrap();
    source.slots = self::source().slots;
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 7);
    let mut expected = source.clone();
    expected.slots[1].action = plugin(Verb::FileMenu);
    expected.app_overrides[0].slots[1].action =
        ActionSpec::Selection(SelectionAction::OpenLinks {});
    let requested = [routes[3].clone(), routes[1].clone()];
    let change = plan(&source, &bindings, &none, &requested).unwrap();
    assert_eq!(change.after, expected);
    assert_eq!(change.rows[0].route, Route::EaClip(Verb::FileMenu));
    assert_eq!(change.rows[1].route, Route::OpenLinks);
    let mut forged = routes[5].clone();
    forged["wheel_route"]["action"] = json!("open-links");
    assert!(plan(&source, &bindings, &none, &[forged]).is_err());
}

#[test]
fn reused_ids_and_nonstandard_commands_do_not_supply_common_routes() {
    let mut source = common();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    let mut scene = legacy("搜索选中", 2);
    scene.scene = Some("work".into());
    scene.position = source.slots[4].position;
    source
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    source.app_overrides[0].slots = vec![source.slots[4].clone(), scene];
    assert_eq!(
        list(&source, &bindings, &none),
        [routes[0].clone(), routes[2].clone()]
    );

    source.app_overrides.clear();
    source.slots[4].label = "文件菜单".into();
    source.slots[4].action = source.slots[0].action.clone();
    let ActionSpec::External(disabled) = &mut source.slots[1].action else {
        panic!()
    };
    disabled.disabled_reason = Some("已停用".into());
    let ActionSpec::External(extra) = &mut source.slots[2].action else {
        panic!()
    };
    extra.command.args.push("custom".into());
    let remaining = list(&source, &bindings, &none);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["wheel_route"]["action"], "file-menu");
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
