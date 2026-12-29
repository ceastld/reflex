use super::*;
use crate::{
    reflex_home::direct::routes::tests::{application_routes, collection_and_extras},
    wheel_scenes::{resolve_for_target, TargetContext},
    wheels::WheelActionRef,
};
use omnitrigger_core::WindowRole;

fn trigger(wheel: &WheelDefinition) -> [settings::Binding; 1] {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    [binding]
}

fn fixture(wheel: &WheelDefinition) -> (Change, Picks, [settings::Binding; 1]) {
    let bindings = trigger(wheel);
    let none = ExcludedApplications::default();
    let entries: Vec<_> = list(wheel, &bindings, &none)
        .into_iter()
        .filter(|item| {
            matches!(
                item["wheel_route"]["action"].as_str(),
                Some("collect-copy" | "save-page-link" | "save-selected-link")
            )
        })
        .collect();
    let change = plan(wheel, &bindings, &none, &entries).unwrap();
    let all = change.quick_picks(change.extras(&bindings, &none)).unwrap();
    (change, all, bindings)
}

fn resolve(wheel: &WheelDefinition, process: &str) -> (WheelDefinition, Vec<WheelSlotKey>) {
    let scenes = crate::scenes::compile(
        &serde_json::from_value(json!({"editor": {"process_scope":{"allow":["notepad"]}}}))
            .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let (image, role) = if process == "@desktop" {
        ("explorer.exe", WindowRole::Desktop)
    } else {
        (process, WindowRole::Application)
    };
    resolve_for_target(
        wheel,
        &scenes,
        Some(process),
        TargetContext {
            process: Some(image),
            role,
        },
    )
}

#[test]
fn trial_uses_only_selected_eaclip_replacements_from_eleven_rows_and_eleven_extras() {
    use Verb::*;
    let saved = collection_and_extras();
    let (change, all, bindings) = fixture(&saved);
    assert_eq!(change.rows.len(), 11);
    assert_eq!(all.extra.as_ref().unwrap().selected.len(), 11);
    let mut filter = QuickFilter::default();
    assert!(filter.select(&change, &all, Some(Some("Chrome.EXE"))));
    assert!(filter.set_note_target(&change, &all, OpenFavorites, NewNote));
    let picks = filter.full(&change, &all).unwrap();
    let trial = Trial::new(&change, &picks, &bindings, &Default::default()).unwrap();
    assert_eq!(trial.count(), 16);
    assert_eq!(trial.wheel_id(), saved.id);
    for (process, first, page, note) in [
        ("chrome.exe", CollectSelection, SavePageLink, NewNote),
        ("@desktop", SaveSelectedFiles, SaveTypedLink, OpenFavorites),
        (
            "other.exe",
            CollectSelection,
            SaveSelectedLink,
            OpenFavorites,
        ),
    ] {
        let (mut view, keys) = resolve(&saved, process);
        let original = view.clone();
        let mask = trial.project(&saved, &mut view, &keys).unwrap();
        for (i, slot) in view.slots.iter().enumerate() {
            let old = &original.slots[i];
            assert_eq!(slot.position, old.position);
            let action = match i {
                0 => Some(first),
                1 => Some(page),
                5 => Some(note),
                _ => None,
            };
            assert_eq!(mask[i], action.is_some());
            if let Some(verb) = action {
                assert_eq!(slot.action, direct(verb));
                assert_eq!(slot.label, verb.wheel_label());
            } else {
                assert_eq!(slot.action, ActionSpec::Notification);
                assert_eq!(slot.label, old.label);
            }
        }
    }
    assert_eq!(saved, change.before);
}

#[test]
fn trial_keeps_one_cell_and_rejects_other_layouts_stale_wheels_and_bad_keys_atomically() {
    let saved = collection_and_extras();
    let (change, all, bindings) = fixture(&saved);
    let chrome = &saved.app_overrides[0];
    let picks = QuickFilter::focus_cell(&change, &all, Some(&chrome.process), &chrome.slots[5])
        .unwrap()
        .picked(&change, &all)
        .unwrap();
    let trial = Trial::new(&change, &picks, &bindings, &Default::default()).unwrap();
    assert_eq!(trial.count(), 1);
    let reject = |wheel: &WheelDefinition,
                  (mut view, keys): (WheelDefinition, Vec<WheelSlotKey>)| {
        let old = view.clone();
        assert!(trial.project(wheel, &mut view, &keys).is_err());
        assert_eq!(view, old);
    };
    reject(&saved, resolve(&saved, "other.exe"));
    let (mut view, keys) = resolve(&saved, "chrome.exe");
    let mut changed = saved.clone();
    changed.slots[2].label.push('2');
    reject(&changed, (view.clone(), keys.clone()));
    let mut wrong = keys.clone();
    wrong[5].application = None;
    reject(&saved, (view.clone(), wrong));
    let mut repeated = keys.clone();
    repeated[5] = repeated[4].clone();
    reject(&saved, (view.clone(), repeated));
    let mut forged = view.clone();
    forged.slots[5].action = direct(Verb::OpenFavorites);
    reject(&saved, (forged, keys.clone()));
    assert_eq!(
        trial.project(&saved, &mut view, &keys).unwrap(),
        [false, false, false, false, false, true]
    );
}

#[test]
fn trial_follows_source_indices_when_a_scene_hides_or_replaces_a_slot() {
    let mut saved = collection_and_extras();
    let scene = WheelSlot {
        label: "场景搜索".into(),
        action: ActionSpec::ShowSearch,
        scene: Some("editor".into()),
        position: saved.slots[2].position,
    };
    saved.slots.insert(0, scene);
    let (change, picks, bindings) = fixture(&saved);
    let trial = Trial::new(&change, &picks, &bindings, &Default::default()).unwrap();
    for (process, first) in [("notepad.exe", 0), ("other.exe", 1)] {
        let (mut view, keys) = resolve(&saved, process);
        assert_eq!(keys[0].source_index, first);
        let mask = trial.project(&saved, &mut view, &keys).unwrap();
        if first == 0 {
            assert!(!mask[0]);
            assert_eq!(view.slots[0].label, "场景搜索");
            assert_eq!(view.slots[0].action, ActionSpec::Notification);
        }
        let index = keys.iter().position(|key| key.source_index == 1).unwrap();
        assert!(mask[index]);
        assert_eq!(view.slots[index].action, direct(Verb::CollectSelection));
    }
}

#[test]
fn trial_keeps_same_named_reopen_targets_separate_and_ignores_chrome_commands() {
    let saved = application_routes();
    let bindings = trigger(&saved);
    let none = ExcludedApplications::default();
    let mut entries = list(&saved, &bindings, &none);
    let second = entries.pop().unwrap();
    entries.truncate(5);
    entries.push(second);
    let change = plan(&saved, &bindings, &none, &entries).unwrap();
    let trial = Trial::new(&change, &Picks::default(), &bindings, &none).unwrap();
    assert_eq!(trial.count(), 2);
    let (mut view, keys) = resolve(&saved, "@desktop");
    let mask = trial.project(&saved, &mut view, &keys).unwrap();
    assert!(mask[4] && mask[5]);
    assert_eq!(view.slots[4].action, direct(Verb::Reopen));
    assert_eq!(view.slots[5].action, direct(Verb::ReopenList));
    let (mut view, keys) = resolve(&saved, "chrome.exe");
    assert!(trial.project(&saved, &mut view, &keys).is_err());
}

#[test]
fn trial_rejects_copy_cleanup_forged_plans_and_disabled_bindings() {
    let (mut change, all, mut bindings) = fixture(&collection_and_extras());
    let none = ExcludedApplications::default();
    assert!(Trial::new(&change, &Picks::default(), &bindings, &none).is_err());
    let mut cleanup = all.clone();
    let extra = cleanup.extra.as_mut().unwrap();
    let (index, _) = extra.alternate_page.unwrap();
    extra.switch_page(index);
    extra.selected.insert(index);
    assert!(Trial::new(&change, &cleanup, &bindings, &none).is_err());
    bindings[0].enabled = false;
    assert!(Trial::new(&change, &all, &bindings, &none).is_err());
    bindings[0].enabled = true;
    change.after.slots[0].action = ActionSpec::Notification;
    assert!(Trial::new(&change, &all, &bindings, &none).is_err());
}

#[test]
fn trial_rejects_additions_and_a_legacy_package_even_with_a_valid_menu_in_the_batch() {
    use crate::reflex_home::direct::tests::{clipboard, wheel};
    use crate::wheel_workspace::position_slots;

    let none = ExcludedApplications::default();
    let mut package = wheel(&clipboard(json!({"profile":"product"})));
    position_slots(&mut package.slots);
    let mut addition = crate::wheels::Wheels::default().wheels.remove(0);
    position_slots(&mut addition.slots);
    addition
        .copy_layout_to_application(None, "chrome.exe")
        .unwrap();
    for saved in [package, addition] {
        let bindings = trigger(&saved);
        let entries = list(&saved, &bindings, &none);
        let change = plan(&saved, &bindings, &none, &entries).unwrap();
        assert!(Trial::new(&change, &Picks::default(), &bindings, &none).is_err());
        if let Some(quick) = change.quick_picks(Extras::default()) {
            let trial = Trial::new(&change, &quick, &bindings, &none).unwrap();
            let (mut view, keys) = resolve(&saved, "other.exe");
            assert_eq!(
                trial.project(&saved, &mut view, &keys).unwrap(),
                [false, true]
            );
            assert_eq!(view.slots[1].action, direct(Verb::FileMenu));
        }
    }
}
