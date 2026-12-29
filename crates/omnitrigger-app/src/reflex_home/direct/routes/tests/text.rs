use super::*;

const COPY: Route = Route::EaClip(Verb::CollectCopy);
const TEXT: Route = Route::EaClip(Verb::CollectSelection);

fn copy_index(change: &Change, process: Option<&str>) -> usize {
    change
        .rows
        .iter()
        .position(|row| row.process.as_deref() == process && row.route == COPY)
        .unwrap()
}

#[test]
fn text_picks_remember_skipped_cells_and_keep_the_original_proposal() {
    let mut wheel = collection_routes();
    // 清空桌面下标 0，原来的复制格移至下标 0，其方位保持不变。
    wheel.app_overrides[1].slots.swap(0, 1);
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let mut entries = list(&wheel, &bindings, &none);
    entries.retain(|item| item["wheel_route"]["action"] != Verb::SaveTypedLink.id());
    assert_eq!(entries.len(), 11);
    entries.extend(super::super::cleanup(&wheel, &bindings, &none));
    entries.reverse();
    let change = plan(&wheel, &bindings, &none, &entries).unwrap();
    assert_eq!(change.counts(), (11, 0, 1));
    let common = copy_index(&change, None);
    let mut picks = Picks {
        skipped: BTreeSet::from([common]),
        alternatives: (0..change.rows.len())
            .filter(|&i| change.allows_text(i))
            .map(|i| (i, Verb::CollectSelection))
            .collect(),
        ..Picks::default()
    };
    assert_eq!(picks.alternatives.len(), 5);
    let rows = change.effective_rows(&picks);
    assert_eq!(rows[common].route, TEXT);
    assert_eq!(rows[common].label, "选中收藏");
    assert_eq!(rows[copy_index(&change, Some("@desktop"))].route, COPY);

    let partial = change.picked(&picks, &bindings, &none).unwrap();
    let mut expected = change.after.clone();
    expected.slots[0] = wheel.slots[0].clone();
    for app in &mut expected.app_overrides {
        if app.process == "@desktop" {
            assert_eq!(app.slots[0].action, plugin(Verb::CollectCopy));
            assert_eq!(
                app.slots[0].position,
                wheel.app_overrides[1].slots[1].position
            );
        } else {
            app.slots[0].label = "选中收藏".into();
            app.slots[0].action = plugin(Verb::CollectSelection);
        }
    }
    assert_eq!(partial.after, expected);
    assert_eq!(partial.counts(), (10, 0, 1));
    assert!(partial.rows.iter().eq(rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (i != common).then_some(r))));

    picks.skipped.clear();
    let full = change.picked(&picks, &bindings, &none).unwrap();
    expected.slots[0].action = plugin(Verb::CollectSelection);
    assert_eq!(full.after, expected);
    assert_eq!(full.rows, rows);
    assert_eq!(change, plan(&wheel, &bindings, &none, &entries).unwrap());
    assert_eq!(
        change.picked(&Picks::default(), &bindings, &none).unwrap(),
        change
    );
}

#[test]
fn text_picks_reject_invalid_indices_shell_layouts_and_forged_cli_actions() {
    let mut wheel = collection_routes();
    wheel
        .copy_layout_to_application(None, "ExpLorer.EXE")
        .unwrap();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let entries = list(&wheel, &bindings, &none);
    let change = plan(&wheel, &bindings, &none, &entries).unwrap();
    let mut forged = entries
        .iter()
        .find(|item| item["wheel_route"]["action"] == "collect-copy")
        .unwrap()
        .clone();
    forged["wheel_route"]["action"] = json!("collect-selection");
    assert!(plan(&wheel, &bindings, &none, &[forged]).is_err());
    let common = copy_index(&change, None);
    for invalid in [
        copy_index(&change, Some("@desktop")),
        copy_index(&change, Some("ExpLorer.EXE")),
        change
            .rows
            .iter()
            .position(|row| row.route != COPY)
            .unwrap(),
        change.rows.len(),
    ] {
        assert!(!change.allows_text(invalid));
        let mut picks = Picks {
            alternatives: BTreeMap::from([
                (common, Verb::CollectSelection),
                (invalid, Verb::CollectSelection),
            ]),
            ..Picks::default()
        };
        assert!(change.picked(&picks, &bindings, &none).is_err());
        picks.skipped.insert(invalid);
        assert!(change.picked(&picks, &bindings, &none).is_err());
    }
}

#[test]
fn text_picks_check_hidden_targets_coordinates_and_live_application_scope() {
    let mut wheel = collection_routes();
    let mut hidden = slot("另一个名称", plugin(Verb::CollectSelection));
    let ActionSpec::Plugin(reference) = &mut hidden.action else {
        panic!()
    };
    reference.action_version += 1;
    reference.parameters.insert("extra".into(), json!(true));
    hidden.scene = Some("work".into());
    hidden.position = wheel.slots[2].position;
    wheel.slots.push(hidden);
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let mut change = plan(&wheel, &bindings, &none, &list(&wheel, &bindings, &none)).unwrap();
    let common = copy_index(&change, None);
    let chrome = copy_index(&change, Some("Chrome.EXE"));
    assert!(!change.allows_text(common));
    let mut picks = Picks {
        alternatives: BTreeMap::from([(common, Verb::CollectSelection)]),
        ..Picks::default()
    };
    assert!(change.picked(&picks, &bindings, &none).is_err());
    picks.alternatives = BTreeMap::from([(chrome, Verb::CollectSelection)]);
    let selected = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(selected.rows[chrome].route, TEXT);
    assert_eq!(selected.rows[common].route, COPY);
    let blocked = ExcludedApplications::new(vec!["chrome".into()]).unwrap();
    assert!(change.picked(&picks, &bindings, &blocked).is_err());
    let mut shadow = slot("同位场景", ActionSpec::Notification);
    shadow.position = Some(change.rows[chrome].position);
    shadow.scene = Some("work".into());
    change.before.app_overrides[0].slots.push(shadow);
    assert!(!change.allows_text(chrome));
    assert!(change.picked(&picks, &bindings, &none).is_err());
}

#[test]
fn save_paths_is_an_explicit_shell_choice_and_never_applies_to_text_layouts() {
    let mut wheel = collection_routes();
    wheel
        .copy_layout_to_application(None, "Explorer.EXE")
        .unwrap();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let entries = list(&wheel, &bindings, &none);
    let change = plan(&wheel, &bindings, &none, &entries).unwrap();
    let mut expected = change.after.clone();
    let verb = Verb::SaveSelectedFiles;
    let mut picks = Picks::default();
    for process in ["@desktop", "Explorer.EXE"] {
        let index = copy_index(&change, Some(process));
        assert_eq!(change.alternative(index), Some(verb));
        picks.alternatives.insert(index, verb);
        let slot = &mut expected
            .app_overrides
            .iter_mut()
            .find(|a| a.process == process)
            .unwrap()
            .slots[0];
        slot.label = verb.wheel_label().into();
        slot.action = plugin(verb);
    }
    assert_eq!(
        change.picked(&picks, &bindings, &none).unwrap().after,
        expected
    );
    for process in [None, Some("Chrome.EXE")] {
        let index = copy_index(&change, process);
        picks.alternatives.insert(index, verb);
        assert!(change.picked(&picks, &bindings, &none).is_err());
        picks.alternatives.remove(&index);
    }
    let mut hidden = slot("别名", plugin(verb));
    hidden.scene = Some("other".into());
    hidden.position = wheel.slots[2].position;
    wheel.app_overrides[1].slots.push(hidden);
    let mismatch = plan(&wheel, &bindings, &none, &entries).unwrap();
    assert!(mismatch
        .alternative(copy_index(&mismatch, Some("@desktop")))
        .is_none());
    assert!(mismatch.picked(&picks, &bindings, &none).is_err());
}
