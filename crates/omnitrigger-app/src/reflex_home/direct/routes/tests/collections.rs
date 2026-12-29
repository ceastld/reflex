use super::*;

fn has(entries: &[Value], process: &str, verb: Verb) -> bool {
    entries.iter().any(|entry| {
        let row = &entry["wheel_route"];
        row["process"] == process && row["action"] == verb.id()
    })
}

#[test]
fn six_layouts_distinguish_current_page_typed_link_selected_link_and_copy() {
    let source = collection_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entries = list(&source, &bindings, &none);
    assert_eq!(entries.len(), 12);
    assert!(entries
        .iter()
        .all(|entry| entry["wheel_route"]["operation"] == "replace"));
    let change = plan(&source, &bindings, &none, &entries).unwrap();
    let mut expected = source.clone();
    for (layout, slots) in std::iter::once(&mut expected.slots)
        .chain(expected.app_overrides.iter_mut().map(|app| &mut app.slots))
        .enumerate()
    {
        slots[0].label = "复制选区收藏".into();
        slots[0].action = plugin(Verb::CollectCopy);
        match layout {
            1 => {
                slots[1].label = "收藏网页链接".into();
                slots[1].action = plugin(Verb::SavePageLink);
            }
            2 => {
                slots[1].label = "手动收藏网址".into();
                slots[1].action = plugin(Verb::SaveTypedLink);
            }
            _ => {
                slots[1].label = "收藏选中网址".into();
                slots[1].action = plugin(Verb::SaveSelectedLink);
            }
        }
    }
    assert_eq!(change.before, source);
    assert_eq!(change.after, expected);
    for row in &change.rows {
        assert!(!row.added);
        let original = match row.route {
            Route::EaClip(Verb::CollectCopy) => "选中收藏",
            Route::EaClip(Verb::SavePageLink | Verb::SaveSelectedLink | Verb::SaveTypedLink) => {
                "网页收藏"
            }
            _ => panic!("不应添加其他用途"),
        };
        assert_eq!(row.label, original);
    }
    assert!(list(&expected, &bindings, &none).is_empty());
}

#[test]
fn selected_link_is_an_explicit_per_layout_decision_and_cannot_impersonate_a_page() {
    let source = collection_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let selected = list(&source, &bindings, &none)
        .into_iter()
        .find(|entry| {
            entry["wheel_route"]["process"] == "Code.exe"
                && entry["wheel_route"]["action"] == "save-selected-link"
        })
        .unwrap();
    let change = plan(&source, &bindings, &none, std::slice::from_ref(&selected)).unwrap();
    let mut expected = source.clone();
    let target = &mut expected.app_overrides[2].slots[1];
    target.action = plugin(Verb::SaveSelectedLink);
    target.label = "收藏选中网址".into();
    assert_eq!(change.after, expected);
    for (field, value) in [
        ("action", "save-page-link"),
        ("process", "Chrome.EXE"),
        ("process", "@desktop"),
    ] {
        let mut forged = selected.clone();
        forged["wheel_route"][field] = json!(value);
        assert!(plan(&source, &bindings, &none, &[selected.clone(), forged]).is_err());
    }
}

#[test]
fn hidden_names_and_renamed_plugin_references_block_only_the_duplicate_target() {
    let mut source = collection_routes();
    let bindings = trigger(&source);
    let mut hidden = slot("旧版入口", plugin(Verb::SavePageLink));
    let ActionSpec::Plugin(reference) = &mut hidden.action else {
        panic!()
    };
    reference.action_version += 1;
    reference.parameters.insert("existing".into(), json!(true));
    hidden.scene = Some("work".into());
    hidden.position = source.slots[2].position;
    source.app_overrides[0].slots.push(hidden.clone());
    hidden.action = ActionSpec::Notification;
    hidden.label = " 收藏选中网址 ".into();
    source.app_overrides[2].slots.push(hidden.clone());
    hidden.label = "另一个名字".into();
    hidden.action = plugin(Verb::CollectCopy);
    source.app_overrides[3].slots.push(hidden);
    let entries = list(&source, &bindings, &ExcludedApplications::default());
    assert_eq!(entries.len(), 9);
    assert!(!has(&entries, "Chrome.EXE", Verb::SavePageLink));
    assert!(!has(&entries, "Code.exe", Verb::SaveSelectedLink));
    assert!(!has(&entries, "reader.exe", Verb::CollectCopy));
}

#[test]
fn conflicting_commands_or_shared_ids_block_only_the_affected_collection() {
    let mut source = collection_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let mut alternate = legacy("选中收藏", 1);
    let ActionSpec::External(entry) = &mut alternate.action else {
        panic!()
    };
    entry.command.program = r"C:\Alternate\QuickerStarter.exe".into();
    for mut other in [alternate, legacy("自定义用途", 1)] {
        other.scene = Some("work".into());
        other.position = source.slots[2].position;
        let mut altered = source.clone();
        altered.app_overrides[2].slots.push(other);
        let entries = list(&altered, &bindings, &none);
        assert_eq!(entries.len(), 6);
        assert!(entries
            .iter()
            .all(|entry| entry["wheel_route"]["action"] != "collect-copy"));
    }
    source.app_overrides[2].slots[1].action = legacy("网页收藏", 8).action;
    let entries = list(&source, &bindings, &none);
    assert_eq!(entries.len(), 6);
    assert!(entries
        .iter()
        .all(|entry| entry["wheel_route"]["action"] == "collect-copy"));
}

#[test]
fn application_triggers_exclusions_and_copy_safety_are_checked_before_review() {
    let mut source = collection_routes();
    for process in [
        "@taskbar",
        "chrome",
        "WindowsTerminal.exe",
        "cliphost-app.exe",
    ] {
        source.copy_layout_to_application(None, process).unwrap();
    }
    let mut bindings = trigger(&source);
    let excluded = ExcludedApplications::new(vec!["reader".into()]).unwrap();
    let entries = list(&source, &bindings, &excluded);
    assert!(has(&entries, "@desktop", Verb::CollectCopy));
    assert!(!has(&entries, "WindowsTerminal.exe", Verb::CollectCopy));
    assert!(!has(&entries, "chrome", Verb::SaveSelectedLink));
    assert!(!has(&entries, "chrome", Verb::SavePageLink));
    assert!(entries.iter().all(|entry| !matches!(
        entry["wheel_route"]["process"].as_str(),
        Some("@taskbar" | "cliphost-app.exe" | "reader.exe")
    )));
    bindings[0].spec.process_scope.allow = vec!["Code".into()];
    let restricted = list(&source, &bindings, &excluded);
    assert!(has(&restricted, "Code.exe", Verb::CollectCopy));
    assert!(restricted.iter().all(|entry| matches!(
        entry["wheel_route"]["process"].as_str(),
        None | Some("Code.exe")
    )));
    assert!(plan(&source, &bindings, &excluded, &entries).is_err());
}
