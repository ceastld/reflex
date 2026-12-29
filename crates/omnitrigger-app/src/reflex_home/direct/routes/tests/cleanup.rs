use super::super::cleanup as clear_entries;
use super::*;

fn fixture() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    position_slots(&mut wheel.slots);
    wheel.copy_layout_to_application(None, "@desktop").unwrap();
    let mut hidden = legacy("贴边隐藏", 2);
    let ActionSpec::External(call) = &mut hidden.action else {
        panic!()
    };
    call.disabled_reason = Some("PRIVATE".into());
    let mut scene = slot("场景保留", ActionSpec::Notification);
    scene.scene = Some("work".into());
    let slots = &mut wheel.app_overrides[0].slots;
    *slots = vec![
        legacy("网页收藏", 1),
        legacy("设置菜单", 3),
        hidden,
        legacy("云笔记", 4),
        slot("保留", ActionSpec::Notification),
        scene,
    ];
    position_slots(slots);
    wheel.validate().unwrap();
    wheel
}

#[test]
fn typed_desktop_link_and_clear_are_exclusive_and_never_reoffered_for_a_proposed_cell() {
    let source = fixture();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entry = |operation: &str, action: &str| {
        json!({"wheel_route":{
            "wheel":source.id, "process":"@desktop", "position":source.app_overrides[0].slots[0].position,
            "operation":operation, "action":action
        }})
    };
    let typed = entry("replace", "save-typed-link");
    let clear = entry("clear", "clear-desktop-page");
    assert!(list(&source, &bindings, &none).contains(&typed));
    assert!(clear_entries(&source, &bindings, &none).contains(&clear));
    assert!(plan(&source, &bindings, &none, &[typed.clone(), clear.clone()]).is_err());
    for item in [typed, clear] {
        let change = plan(&source, &bindings, &none, &[item]).unwrap();
        let extra = change.extras(&bindings, &none);
        assert!(extra.alternate_page.is_none());
        assert!(extra
            .rows
            .iter()
            .all(|row| row.position != change.rows[0].position));
        assert_eq!(
            change.picked(&Picks::default(), &bindings, &none).unwrap(),
            change
        );
    }
}

#[test]
fn typed_link_requires_a_unique_desktop_target_but_can_replace_the_last_ordinary_slot() {
    let mut source = fixture();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let typed = list(&source, &bindings, &none)
        .into_iter()
        .find(|entry| entry["wheel_route"]["action"] == "save-typed-link")
        .unwrap();
    let request = [typed];
    for mut other in [
        slot(" 手动收藏网址 ", ActionSpec::Notification),
        slot("别名", plugin(Verb::SaveTypedLink)),
    ] {
        if let ActionSpec::Plugin(reference) = &mut other.action {
            reference.action_version += 1;
            reference.parameters.insert("extra".into(), json!(true));
        }
        let mut changed = source.clone();
        let hidden = &mut changed.app_overrides[0].slots[5];
        hidden.label = other.label;
        hidden.action = other.action;
        assert!(plan(&changed, &bindings, &none, &request).is_err());
        assert_eq!(clear_entries(&changed, &bindings, &none).len(), 2);
    }
    let slots = &mut source.app_overrides[0].slots;
    slots.retain(|slot| slot.label == "网页收藏" || slot.scene.is_some());
    assert!(clear_entries(&source, &bindings, &none).is_empty());
    assert_eq!(
        plan(&source, &bindings, &none, &request).unwrap().counts(),
        (1, 0, 0)
    );
    let excluded = ExcludedApplications::new(vec!["explorer".into()]).unwrap();
    assert!(plan(&source, &bindings, &excluded, &request).is_err());
    bindings[0].enabled = false;
    assert!(plan(&source, &bindings, &none, &request).is_err());
}

#[test]
fn explicit_cleanup_keeps_original_coordinates_for_mixed_replacements_and_additions() {
    let mut source = fixture();
    source
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let clear = clear_entries(&source, &bindings, &none);
    assert_eq!(clear.len(), 2);
    assert!(!json!(clear).to_string().contains("PRIVATE"));
    for (index, action) in [(0, "clear-desktop-page"), (2, "clear-disabled-hide")] {
        assert!(clear.contains(&json!({"wheel_route":{
            "wheel":source.id, "process":"@desktop", "operation":"clear", "action":action,
            "position":source.app_overrides[0].slots[index].position
        }})));
    }
    let regular = list(&source, &bindings, &none);
    assert!(regular
        .iter()
        .all(|entry| entry["wheel_route"]["operation"] != "clear"));
    let mut request = clear;
    request.extend(regular.into_iter().filter(|entry| {
        matches!(
            entry["wheel_route"]["action"].as_str(),
            Some("edit-wheel" | "new-note" | "file-menu")
        )
    }));
    let change = plan(&source, &bindings, &none, &request).unwrap();
    assert_eq!(change.counts(), (2, 1, 2));
    let mut expected = source.clone();
    let slots = &mut expected.app_overrides[0].slots;
    slots[1].label = "编辑轮盘".into();
    slots[1].action = ActionSpec::EditWheel {};
    slots[3].label = "新建笔记".into();
    slots[3].action = plugin(Verb::NewNote);
    slots.remove(2);
    slots.remove(0);
    expected.app_overrides[1].slots.push(
        chrome_picker::history_additions(&source)
            .into_iter()
            .find(|s| s.action == plugin(Verb::FileMenu))
            .unwrap(),
    );
    assert_eq!(change.before, source);
    assert_eq!(change.after, expected);
    assert!(clear_entries(&change.after, &bindings, &none).is_empty());
}

#[test]
fn subset_preserves_skipped_slots_and_keeps_the_second_addition_in_place() {
    let mut source = fixture();
    source
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let mut request = clear_entries(&source, &bindings, &none);
    request.extend(list(&source, &bindings, &none).into_iter().filter(|entry| {
        matches!(
            entry["wheel_route"]["action"].as_str(),
            Some("edit-wheel" | "new-note" | "file-menu" | "clip-toggle")
        )
    }));
    let full = plan(&source, &bindings, &none, &request).unwrap();
    assert_eq!(full.counts(), (2, 2, 2));
    assert_eq!(
        full.subset(&BTreeSet::new(), &bindings, &none).unwrap(),
        full
    );
    let mut skipped = BTreeSet::new();
    for (i, row) in full.rows.iter().enumerate() {
        if row.route != Route::EaClip(Verb::ClipToggle) {
            skipped.insert(i);
        }
    }
    let mut expected = source.clone();
    let second = full.after.app_overrides[1].slots.last().unwrap();
    assert_eq!(second.action, plugin(Verb::ClipToggle));
    expected.app_overrides[1].slots.push(second.clone());
    let only_second = full.subset(&skipped, &bindings, &none).unwrap();
    assert_eq!(only_second.counts(), (0, 1, 0));
    assert_eq!(only_second.after, expected);

    skipped.retain(|&i| {
        !matches!(
            full.rows[i].route,
            Route::ClearDesktopPage | Route::EaClip(Verb::NewNote)
        )
    });
    let partial = full.subset(&skipped, &bindings, &none).unwrap();
    assert_eq!(Row::counts(selected_rows(&full.rows, &skipped)), (1, 1, 1));
    assert_eq!(partial.counts(), (1, 1, 1));
    let slots = &mut expected.app_overrides[0].slots;
    slots[3].label = "新建笔记".into();
    slots[3].action = plugin(Verb::NewNote);
    slots.remove(0);
    assert_eq!(partial.before, source);
    assert_eq!(partial.after, expected);
}

#[test]
fn a_scene_cannot_be_the_last_slot_and_a_duplicate_cannot_clear_twice() {
    let mut source = fixture();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    source.app_overrides[0]
        .slots
        .retain(|s| matches!(s.label.as_str(), "网页收藏" | "贴边隐藏" | "场景保留"));
    let entries = clear_entries(&source, &bindings, &none);
    assert_eq!(entries.len(), 2);
    assert!(plan(&source, &bindings, &none, &entries).is_err());
    for entry in &entries {
        assert!(plan(&source, &bindings, &none, &[entry.clone(), entry.clone()]).is_err());
        let change = plan(&source, &bindings, &none, std::slice::from_ref(entry)).unwrap();
        assert_eq!(change.counts(), (0, 0, 1));
        assert_eq!(change.after.app_overrides[0].slots.len(), 2);
        assert!(clear_entries(&change.after, &bindings, &none).is_empty());
    }
}

#[test]
fn only_the_listed_desktop_position_and_original_operation_can_be_cleared() {
    let mut source = fixture();
    source
        .copy_layout_to_application(Some("@desktop"), "reader.exe")
        .unwrap();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entries = clear_entries(&source, &bindings, &none);
    assert_eq!(entries.len(), 2);
    for (key, value) in [
        ("process", json!("reader.exe")),
        ("process", Value::Null),
        ("operation", json!("replace")),
        ("action", json!("clear")),
        ("position", json!(source.app_overrides[0].slots[1].position)),
        ("position", json!(source.app_overrides[0].slots[3].position)),
    ] {
        let mut forged = entries.clone();
        forged[0]["wheel_route"][key] = value;
        assert!(plan(&source, &bindings, &none, &forged).is_err());
    }
    let mut alias = legacy("其他用途", 1);
    alias.position = source.app_overrides[1].slots[4].position;
    source.app_overrides[1].slots[4] = alias;
    let remaining = clear_entries(&source, &bindings, &none);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["wheel_route"]["action"], "clear-disabled-hide");
    assert!(plan(&source, &bindings, &none, &entries).is_err());
}

#[test]
fn disabled_reason_scene_overlap_and_desktop_trigger_are_rechecked() {
    let source = fixture();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entries = clear_entries(&source, &bindings, &none);
    for reason in [None, Some("  ".into())] {
        let mut changed = source.clone();
        let slots = &mut changed.app_overrides[0].slots;
        let ActionSpec::External(call) = &mut slots[2].action else {
            panic!()
        };
        call.disabled_reason = reason;
        slots[5].position = slots[0].position;
        assert!(clear_entries(&changed, &bindings, &none).is_empty());
        assert!(plan(&changed, &bindings, &none, &entries).is_err());
    }
    let mut changed = source.clone();
    for index in [0, 2] {
        changed.app_overrides[0].slots[index].scene = Some("work".into());
    }
    assert!(clear_entries(&changed, &bindings, &none).is_empty());
    let excluded = ExcludedApplications::new(vec!["Explorer.exe".into()]).unwrap();
    assert!(clear_entries(&source, &bindings, &excluded).is_empty());
    bindings[0].spec.process_scope.allow = vec!["chrome".into()];
    assert!(clear_entries(&source, &bindings, &none).is_empty());
    bindings[0].spec.process_scope.allow.clear();
    bindings[0].enabled = false;
    assert!(clear_entries(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &entries).is_err());
}
