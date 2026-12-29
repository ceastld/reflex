use super::*;
use crate::{reflex_home::direct::routes::tests::collection_and_extras, wheels::WheelActionRef};

fn sample(wheel: &WheelDefinition) -> (Change, Picks, [settings::Binding; 1]) {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    let bindings = [binding];
    let none = ExcludedApplications::default();
    // Chrome 设置菜单来自原行，其余设置来自补选。
    let request: Vec<_> = list(wheel, &bindings, &none)
        .into_iter()
        .filter(|item| {
            let row = &item["wheel_route"];
            matches!(
                row["action"].as_str(),
                Some("collect-copy" | "save-page-link" | "save-selected-link")
            ) || (row["action"] == "edit-wheel" && row["process"] == "Chrome.EXE")
        })
        .collect();
    let change = plan(wheel, &bindings, &none, &request).unwrap();
    let picks = change.quick_picks(change.extras(&bindings, &none)).unwrap();
    (change, picks, bindings)
}

#[test]
fn settings_cleanup_defaults_off_then_clears_six_with_or_without_sixteen_other_replacements() {
    let wheel = collection_and_extras();
    let (change, all, bindings) = sample(&wheel);
    let none = ExcludedApplications::default();
    let mut cleanup = SettingsCleanup::new(&change, &all).unwrap();
    assert_eq!((cleanup.targets.len(), cleanup.others), (6, 16));
    assert!(!cleanup.also_replace && cleanup.selected.is_empty());
    assert!(cleanup.picks(&change, &all).is_err());
    cleanup.selected.extend(0..6);
    for also_replace in [false, true] {
        cleanup.also_replace = also_replace;
        let picks = cleanup.picks(&change, &all).unwrap();
        assert_eq!(picks.alternatives, all.alternatives);
        let verified = change.picked(&picks, &bindings, &none).unwrap();
        assert_eq!(verified.counts(), (if also_replace { 22 } else { 6 }, 0, 0));
        let mut expected = if also_replace {
            change.picked(&all, &bindings, &none).unwrap().after
        } else {
            wheel.clone()
        };
        expected.slots.remove(4);
        for app in &mut expected.app_overrides {
            app.slots.remove(4);
        }
        assert_eq!(cleanup.apply(&verified).unwrap(), expected);
        assert_eq!(change.before, wheel);
    }
}

#[test]
fn settings_cleanup_never_replaces_unchecked_settings_or_expands_the_chosen_scope() {
    let wheel = collection_and_extras();
    let (change, all, bindings) = sample(&wheel);
    let none = ExcludedApplications::default();
    let mut filter = QuickFilter::default();
    assert!(filter.toggle(&change, &all, "云笔记", Route::EaClip(Verb::OpenFavorites)));
    let scope = filter.picked(&change, &all).unwrap();
    let mut cleanup = SettingsCleanup::new(&change, &scope).unwrap();
    cleanup.also_replace = true;
    let common = cleanup
        .targets
        .iter()
        .position(|row| row.process.is_none())
        .unwrap();
    cleanup.selected.insert(common);
    assert!(cleanup.picks(&change, &all).is_err());
    let picks = cleanup.picks(&change, &scope).unwrap();
    let verified = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(verified.counts(), (13, 0, 0));
    let after = cleanup.apply(&verified).unwrap();
    assert_eq!(after.slots[4], wheel.slots[5]);
    for (app, old) in after.app_overrides.iter().zip(&wheel.app_overrides) {
        assert_eq!(app.slots[4..], old.slots[4..]);
    }
    let chrome = change.quick_layout(&all, Some("Chrome.EXE")).unwrap();
    let one = SettingsCleanup::new(&change, &chrome).unwrap();
    assert_eq!((one.targets.len(), one.others), (1, 3));
    assert!(cleanup.picks(&change, &chrome).is_err());
}

#[test]
fn settings_cleanup_preserves_the_last_ordinary_slot_even_with_a_scene() {
    let mut wheel = collection_and_extras();
    let slots = &mut wheel.app_overrides[0].slots;
    let mut scene = slots[2].clone();
    scene.scene = Some("work".into());
    *slots = vec![slots[4].clone(), scene];
    let (change, all, bindings) = sample(&wheel);
    let chrome = change.quick_layout(&all, Some("Chrome.EXE")).unwrap();
    assert!(SettingsCleanup::new(&change, &chrome).is_none());
    let mut cleanup = SettingsCleanup::new(&change, &all).unwrap();
    assert_eq!(cleanup.targets.len(), 5);
    cleanup.selected.extend(0..5);
    cleanup.also_replace = true;
    let picks = cleanup.picks(&change, &all).unwrap();
    let verified = change
        .picked(&picks, &bindings, &ExcludedApplications::default())
        .unwrap();
    assert_eq!(
        cleanup.apply(&verified).unwrap().app_overrides[0],
        wheel.app_overrides[0]
    );
}

#[test]
fn settings_cleanup_rejects_invalid_choices_and_changes_to_verified_source_or_result() {
    let (change, all, bindings) = sample(&collection_and_extras());
    let mut cleanup = SettingsCleanup::new(&change, &all).unwrap();
    let mut invalid = all.clone();
    invalid.alternatives.clear();
    assert!(SettingsCleanup::new(&change, &invalid).is_none());
    let mut clear = all.clone();
    let extra = clear.extra.as_mut().unwrap();
    extra.selected.extend(0..extra.rows.len());
    assert!(SettingsCleanup::new(&change, &clear).is_none());
    cleanup.selected.insert(6);
    assert!(cleanup.picks(&change, &all).is_err());
    cleanup.selected = BTreeSet::from([0]);
    let picks = cleanup.picks(&change, &all).unwrap();
    let verify = || {
        change
            .picked(&picks, &bindings, &ExcludedApplications::default())
            .unwrap()
    };
    let mut stale = verify();
    stale.after.app_overrides[0].slots[4].action = ActionSpec::Notification;
    assert!(cleanup.apply(&stale).is_err());
    let mut stale = verify();
    let ActionSpec::External(call) = &mut stale.before.app_overrides[0].slots[4].action else {
        panic!()
    };
    call.command.program = r"C:\Other\QuickerStarter.exe".into();
    assert!(cleanup.apply(&stale).is_err());
    let mut stale = verify();
    let slots = &mut stale.before.app_overrides[0].slots;
    let mut hidden = slots[4].clone();
    hidden.scene = Some("work".into());
    slots.push(hidden);
    assert!(cleanup.apply(&stale).is_err());
    cleanup.targets[0].position.half_step ^= true;
    assert!(cleanup.picks(&change, &all).is_err());
}

#[test]
fn clearing_an_extra_note_uses_the_projected_target_without_also_replacing_anything() {
    let original = collection_and_extras();
    let (change, all, bindings) = sample(&original);
    let mut filter = QuickFilter::default();
    assert!(filter.set_note_target(&change, &all, Verb::OpenFavorites, Verb::SearchFavorites));
    assert!(filter.toggle(&change, &all, "设置菜单", Route::EditWheel));
    let scope = filter.picked(&change, &all).unwrap();
    let mut cleanup = SettingsCleanup::new(&change, &scope).unwrap();
    assert!(cleanup.targets.is_empty());
    assert_eq!(cleanup.optional.len(), 9);
    let note = cleanup
        .optional
        .iter()
        .position(|row| row.process.is_none() && row.route == Route::EaClip(Verb::SearchFavorites))
        .unwrap();
    cleanup.removed.insert(note);
    assert!(cleanup.picks(&change, &all).is_err());
    let picks = cleanup.picks(&change, &scope).unwrap();
    let verified = change
        .picked(&picks, &bindings, &ExcludedApplications::default())
        .unwrap();
    assert_eq!(verified.rows, [cleanup.optional[note].clone()]);
    let mut expected = original.clone();
    assert_eq!(expected.slots.remove(5).label, "云笔记");
    assert_eq!(cleanup.apply(&verified).unwrap(), expected);
    cleanup.removed.insert(cleanup.optional.len());
    assert!(cleanup.picks(&change, &scope).is_err());
    assert!(cleanup.apply(&verified).is_err());
    cleanup.removed.remove(&cleanup.optional.len());
    cleanup.optional[note].position.half_step ^= true;
    assert!(cleanup.picks(&change, &scope).is_err());
    assert!(cleanup.apply(&verified).is_err());
}

#[test]
fn removing_different_groups_cannot_empty_a_layout_even_when_it_has_a_scene() {
    let mut wheel = collection_and_extras();
    let slots = &mut wheel.app_overrides[0].slots;
    let mut scene = slots[2].clone();
    scene.scene = Some("work".into());
    *slots = vec![slots[4].clone(), slots[5].clone(), scene.clone()];
    let (change, all, bindings) = sample(&wheel);
    let chrome = change.quick_layout(&all, Some("Chrome.EXE")).unwrap();
    let mut cleanup = SettingsCleanup::new(&change, &chrome).unwrap();
    assert_eq!((cleanup.targets.len(), cleanup.optional.len()), (1, 1));
    cleanup.selected.insert(0);
    cleanup.removed.insert(0);
    assert!(cleanup
        .picks(&change, &chrome)
        .unwrap_err()
        .contains("至少"));
    cleanup.editing.insert(0);
    assert!(cleanup.picks(&change, &chrome).is_err());
    cleanup.selected.clear();
    let picks = cleanup.picks(&change, &chrome).unwrap();
    let verified = change
        .picked(&picks, &bindings, &ExcludedApplications::default())
        .unwrap();
    let after = cleanup.apply(&verified).unwrap();
    assert_eq!(after.app_overrides[0].slots.len(), 2);
    assert_eq!(
        after.app_overrides[0].slots[0].action,
        ActionSpec::EditWheel {}
    );
    assert_eq!(after.app_overrides[0].slots[1], scene);
    assert_eq!(after.app_overrides[1..], wheel.app_overrides[1..]);
}

#[test]
fn chrome_page_is_never_offered_for_removal_including_its_fallback_layout() {
    let mut wheel = collection_and_extras();
    for chrome in [true, false] {
        if !chrome {
            wheel.app_overrides.remove(0);
        }
        let (change, all, _) = sample(&wheel);
        let cleanup = SettingsCleanup::new(&change, &all).unwrap();
        assert!(cleanup
            .optional
            .iter()
            .all(|row| matches!(row.label.as_str(), "云笔记" | "网页收藏")));
        let pages: Vec<_> = cleanup
            .optional
            .iter()
            .filter(|row| row.label == "网页收藏")
            .collect();
        assert_eq!(pages.iter().any(|r| r.process.is_none()), chrome);
        assert!(pages
            .iter()
            .all(|row| row.process.as_deref() != Some("Chrome.EXE")));
        assert!(pages
            .iter()
            .any(|row| row.process.as_deref() == Some("@desktop")));
    }
}
