use super::*;
use crate::reflex_home::direct::routes::tests::{collection_and_extras, settings_and_notes};
use crate::wheels::WheelActionRef;
use Verb::{NewNote, OpenFavorites as Open, SearchFavorites as Search};

fn trigger(wheel: &WheelDefinition) -> [settings::Binding; 1] {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    [binding]
}

fn mixed() -> (Change, Picks, [settings::Binding; 1]) {
    let wheel = collection_and_extras();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    // Chrome 的新建笔记来自原方案，其余三个布局的打开收藏来自补选。
    let entries: Vec<_> = list(&wheel, &bindings, &none)
        .into_iter()
        .filter(|entry| {
            let row = &entry["wheel_route"];
            matches!(
                row["action"].as_str(),
                Some("collect-copy" | "save-page-link" | "save-selected-link")
            ) || (row["process"] == "Chrome.EXE" && row["action"] == NewNote.id())
        })
        .collect();
    let change = plan(&wheel, &bindings, &none, &entries).unwrap();
    let quick = change.quick_picks(change.extras(&bindings, &none)).unwrap();
    (change, quick, bindings)
}

#[test]
fn note_targets_follow_the_visible_checked_group_without_reviving_deferred_rows() {
    let (change, all, bindings) = mixed();
    let none = ExcludedApplications::default();
    let mut filter = QuickFilter::default();
    assert!(filter.set_note_target(&change, &all, NewNote, Search));
    assert!(filter.select(&change, &all, Some(Some("Code.exe"))));
    assert!(filter.toggle(&change, &all, "云笔记", Route::EaClip(Open)));
    assert!(!filter.can_set_note_target(&change, &all, Open, Search));
    assert!(filter.select(&change, &all, None));
    assert!(filter.set_note_target(&change, &all, Open, NewNote));
    let picks = filter.picked(&change, &all).unwrap();
    assert_eq!(picks.all_selected(&change.rows).len(), 21);
    let extra = picks.effective_extras().unwrap();
    assert_eq!(
        extra
            .rows
            .iter()
            .filter(|row| row.route == Route::EaClip(NewNote))
            .count(),
        2
    );
    assert_eq!(
        change
            .effective_rows(&picks)
            .iter()
            .filter(|row| row.route == Route::EaClip(Search))
            .count(),
        1
    );
    let saved = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(saved.after.slots[5].action, direct(NewNote));
    assert_eq!(saved.after.app_overrides[0].slots[5].action, direct(Search));
    assert_eq!(
        saved.after.app_overrides[1].slots[5].action,
        direct(NewNote)
    );
    assert_eq!(
        saved.after.app_overrides[2].slots[5],
        change.before.app_overrides[2].slots[5]
    );
    assert_eq!(
        change.picked(&all, &bindings, &none).unwrap().after.slots[5].action,
        direct(Open)
    );

    let mut restored = QuickFilter::default();
    restored.restore_note_targets(&picks);
    let full = restored.full(&change, &all).unwrap();
    let (rest, _) = remaining_batch(&change, &full, &saved.after, &bindings, &none).unwrap();
    assert_eq!(rest.rows.len(), 1);
    assert_eq!(rest.rows[0].route, Route::EaClip(Open));
    let mut manual = picks;
    manual.clear_extra_note_targets();
    manual.extra = None;
    let primary = change.picked(&manual, &bindings, &none).unwrap();
    assert_eq!(
        primary.after.app_overrides[0].slots[5].action,
        direct(Search)
    );
    assert_eq!(primary.after.slots[5], change.before.slots[5]);
}

#[test]
fn note_targets_survive_both_settings_cleanup_modes_and_continuation() {
    let (change, all, bindings) = mixed();
    let none = ExcludedApplications::default();
    let mut filter = QuickFilter::default();
    assert!(filter.set_note_target(&change, &all, Open, Search));
    assert!(filter.set_note_target(&change, &all, NewNote, Search));
    let picks = filter.picked(&change, &all).unwrap();
    let mut cleanup = SettingsCleanup::new(&change, &picks).unwrap();
    cleanup.selected.extend(0..cleanup.targets.len());
    let save = |c: &SettingsCleanup| {
        let chosen = c.picks(&change, &picks).unwrap();
        c.apply(&change.picked(&chosen, &bindings, &none).unwrap())
            .unwrap()
    };
    let cleared = save(&cleanup);
    let (rest, choices) = remaining_batch(&change, &picks, &cleared, &bindings, &none).unwrap();
    assert_eq!(rest.rows.len(), 16);
    assert_eq!(
        rest.rows
            .iter()
            .filter(|r| r.route == Route::EaClip(Search))
            .count(),
        4
    );
    cleanup.also_replace = true;
    assert_eq!(
        save(&cleanup),
        rest.picked(&choices, &bindings, &none).unwrap().after
    );
}

#[test]
fn local_note_targets_reject_hidden_conflicts_atomically_and_do_not_expand_scope() {
    let mut wheel = settings_and_notes();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let mut hidden = wheel.slots[2].clone();
    hidden.label = "隐藏别名".into();
    hidden.scene = Some("work".into());
    hidden.action = direct(NewNote);
    let ActionSpec::Plugin(reference) = &mut hidden.action else {
        panic!()
    };
    reference.action_version += 1;
    reference.parameters.insert("extra".into(), json!(true));
    wheel.app_overrides[1].slots.push(hidden);
    let (change, all) = local_batches(&wheel, &bindings, &none).pop().unwrap();
    let mut filter = QuickFilter::default();
    for to in [Open, NewNote, Verb::FileMenu] {
        assert!(!filter.can_set_note_target(&change, &all, Open, to));
        assert!(!filter.set_note_target(&change, &all, Open, to));
    }
    assert_eq!(filter, QuickFilter::default());
    assert!(filter.select(&change, &all, Some(None)));
    assert!(filter.set_note_target(&change, &all, Open, NewNote));
    let full = filter.full(&change, &all).unwrap();
    assert_eq!(full.all_selected(&change.rows).len(), 10);
    let picks = filter.picked(&change, &all).unwrap();
    let saved = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(saved.after.slots[1].action, direct(NewNote));
    assert_eq!(saved.after.app_overrides, wheel.app_overrides);
    assert!(filter.set_note_target(&change, &all, NewNote, Open));
    assert_eq!(filter.full(&change, &all).unwrap(), all);
}

#[test]
fn forged_note_targets_never_authorize_other_positions_verbs_or_sources() {
    let (change, all, bindings) = mixed();
    let none = ExcludedApplications::default();
    let mut filter = QuickFilter::default();
    assert!(filter.set_note_target(&change, &all, Open, Search));
    let picks = filter.picked(&change, &all).unwrap();
    for i in 0..5 {
        let mut bad = picks.clone();
        let item = bad.notes.get_mut(&None).unwrap();
        match i {
            0 => item.projected.route = Route::EaClip(Verb::ClipToggle),
            1 => item.projected.position.half_step ^= true,
            2 => item.source = ActionSpec::Notification,
            3 => item.original.label = "设置菜单".into(),
            _ => item.extra = false,
        }
        assert!(change.picked(&bad, &bindings, &none).is_err());
        assert!(SettingsCleanup::new(&change, &bad).is_none());
        assert!(remaining_batch(&change, &bad, &change.before, &bindings, &none).is_none());
    }
    let mut bad = picks.clone();
    bad.extra = bad.effective_extras();
    assert!(change.picked(&bad, &bindings, &none).is_err());
}
