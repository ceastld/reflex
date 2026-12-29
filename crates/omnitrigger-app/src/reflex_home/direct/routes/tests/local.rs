use super::*;

#[test]
fn subset_uses_review_order_for_identical_labels_and_rechecks_selected_rows() {
    let source = application_routes();
    let mut bindings = trigger(&source);
    let desktop = ExcludedApplications::new(vec!["chrome".into()]).unwrap();
    let entries = list(&source, &bindings, &desktop);
    let reversed = [entries[3].clone(), entries[0].clone()];
    let mut change = plan(&source, &bindings, &desktop, &reversed).unwrap();
    assert_eq!(change.rows[0].label, change.rows[1].label);
    assert_eq!(change.rows[1].route, Route::EaClip(Verb::ReopenList));
    let skip_first = BTreeSet::from([0]);
    assert_eq!(
        change.subset(&skip_first, &bindings, &desktop).unwrap(),
        plan(&source, &bindings, &desktop, &reversed[..1]).unwrap()
    );
    for skipped in [BTreeSet::from([0, 1]), BTreeSet::from([2])] {
        assert!(change.subset(&skipped, &bindings, &desktop).is_err());
    }
    bindings[0].enabled = false;
    assert!(change.subset(&skip_first, &bindings, &desktop).is_err());
    bindings[0].enabled = true;
    change.rows[1].label = "其他名称".into();
    assert!(change.subset(&skip_first, &bindings, &desktop).is_err());
}

#[test]
fn six_edit_cells_and_four_note_cells_allow_independent_in_place_choices() {
    let source = settings_and_notes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entries = list(&source, &bindings, &none);
    assert_eq!(entries.len(), 18);
    let chosen: Vec<_> = entries
        .into_iter()
        .filter(|entry| {
            let route = &entry["wheel_route"];
            let note = match route["process"].as_str() {
                Some("Chrome.EXE") => "search-favorites",
                Some("@desktop") => "open-favorites",
                _ => "new-note",
            };
            route["action"] == "edit-wheel" || route["action"] == note
        })
        .collect();
    assert_eq!(chosen.len(), 10);
    let change = plan(&source, &bindings, &none, &chosen).unwrap();
    let notes = [
        Verb::NewNote,
        Verb::SearchFavorites,
        Verb::OpenFavorites,
        Verb::NewNote,
    ];
    let mut expected = source.clone();
    for (layout, slots) in std::iter::once(&mut expected.slots)
        .chain(expected.app_overrides.iter_mut().map(|app| &mut app.slots))
        .enumerate()
    {
        slots[0].label = "编辑轮盘".into();
        slots[0].action = ActionSpec::EditWheel {};
        if let Some(&verb) = notes.get(layout) {
            slots[1].label = verb.wheel_label().into();
            slots[1].action = plugin(verb);
        }
    }
    assert_eq!(change.before, source);
    assert_eq!(change.after, expected);
    for row in &change.rows {
        assert!(!row.added);
        assert_eq!(
            row.label,
            if row.route == Route::EditWheel {
                "设置菜单"
            } else {
                "云笔记"
            }
        );
    }
    assert!(list(&expected, &bindings, &none).is_empty());
}

#[test]
fn note_choices_are_exclusive_and_clear_is_never_offered() {
    let source = settings_and_notes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entries = list(&source, &bindings, &none);
    let [edit, new, search, open] = &entries[..4] else {
        panic!()
    };
    assert_eq!(edit["wheel_route"]["action"], "edit-wheel");
    assert_eq!(new["wheel_route"]["action"], "new-note");
    assert_eq!(search["wheel_route"]["action"], "search-favorites");
    assert_eq!(open["wheel_route"]["action"], "open-favorites");
    assert!(plan(&source, &bindings, &none, &entries[..3]).is_err());
    let changed = plan(&source, &bindings, &none, &entries[1..2]).unwrap();
    assert!(plan(&changed.after, &bindings, &none, &entries[2..3]).is_err());
    let mut forged = new.clone();
    forged["wheel_route"]["action"] = json!("clear");
    assert!(plan(&source, &bindings, &none, &[edit.clone(), forged]).is_err());
}

#[test]
fn hidden_duplicates_shadowed_cells_and_trigger_scopes_are_respected() {
    let mut source = settings_and_notes();
    let mut bindings = trigger(&source);
    let mut hidden = slot("改名", ActionSpec::EditWheel {});
    hidden.scene = Some("work".into());
    hidden.position = source.slots[2].position;
    source.slots.push(hidden.clone());
    hidden.action = plugin(Verb::OpenFavorites);
    let ActionSpec::Plugin(reference) = &mut hidden.action else {
        panic!()
    };
    reference.action_version += 1;
    reference.parameters.insert("existing".into(), json!(true));
    hidden.position = source.slots[3].position;
    source.slots.push(hidden);
    source.slots[2].label = " 搜索收藏 ".into();
    let chrome = &mut source.app_overrides[0].slots;
    chrome[2].scene = Some("work".into());
    chrome[2].position = chrome[1].position;
    chrome[3].label = " 编辑轮盘 ".into();
    let excluded = ExcludedApplications::new(vec!["EXPLORER.EXE".into()]).unwrap();
    bindings[0].spec.process_scope.allow = vec!["chrome".into(), "explorer".into()];
    let entries = list(&source, &bindings, &excluded);
    assert_eq!(entries.len(), 1);
    assert!(entries[0]["wheel_route"]["process"].is_null());
    assert_eq!(entries[0]["wheel_route"]["action"], "new-note");
    bindings[0].enabled = false;
    assert!(list(&source, &bindings, &excluded).is_empty());
}

#[test]
fn ambiguous_sources_and_even_disabled_aliases_block_the_corresponding_route() {
    let mut source = settings_and_notes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    source.app_overrides[2].slots[1].action = legacy("云笔记", 9).action;
    let entries = list(&source, &bindings, &none);
    assert_eq!(entries.len(), 6);
    assert!(entries
        .iter()
        .all(|entry| entry["wheel_route"]["action"] == "edit-wheel"));
    let mut alias = legacy("另一个用途", 7);
    let ActionSpec::External(action) = &mut alias.action else {
        panic!()
    };
    action.disabled_reason = Some("已停用".into());
    alias.position = source.slots[1].position;
    source.app_overrides[4].slots[1] = alias;
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &entries).is_err());
}

#[test]
fn additional_candidates_do_not_change_previously_selected_routes() {
    for mut source in [application_routes(), collection_routes()] {
        let bindings = trigger(&source);
        let none = ExcludedApplications::default();
        let old: Vec<_> = list(&source, &bindings, &none)
            .into_iter()
            .filter(|entry| entry["wheel_route"]["action"] != "reopen-list")
            .collect();
        let mut expected = plan(&source, &bindings, &none, &old).unwrap();
        for (sector, label) in [(0, "设置菜单"), (1, "云笔记")] {
            let mut item = legacy(label, 90 + sector);
            item.position = Some(WheelPosition {
                ring: 1,
                sector,
                sectors: 8,
                half_step: false,
            });
            source.slots.push(item.clone());
            expected.before.slots.push(item.clone());
            expected.after.slots.push(item);
        }
        assert!(list(&source, &bindings, &none)
            .iter()
            .any(|entry| entry["wheel_route"]["action"] == "edit-wheel"));
        assert_eq!(plan(&source, &bindings, &none, &old).unwrap(), expected);
    }
}
