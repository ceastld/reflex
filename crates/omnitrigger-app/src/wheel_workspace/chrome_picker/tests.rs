use super::*;
use crate::{
    selection_actions::SelectionAction, wheel_workspace::position_slots, wheels::WheelActionRef,
};

fn existing() -> Wheels {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.slots[0].action = ActionSpec::Notification;
    wheel.copy_layout_to_application(None, "code.exe").unwrap();
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let slots = &mut wheel.app_overrides[1].slots;
    position_slots(slots);
    slots[0].label = "改名后".into();
    slots[0].action = chrome_links::LINKS[0].action();
    slots[1].label = "搜索选中".into();
    slots[1].action = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
        url: "https://example.org/search?q=%s".into(),
    });
    slots[2].label = " 超链接MD ".into();
    slots[3].scene = Some("work".into());
    slots[3].action = chrome_links::BLANK.action();
    wheel.validate().unwrap();
    wheels
}

fn assert_choices(picker: &Picker, slots: &[WheelSlot], indices: &[usize]) {
    assert_eq!(slots.len(), indices.len());
    for (slot, &index) in slots.iter().zip(indices) {
        assert_eq!(slot.label, picker.choices()[index].label);
        assert_eq!(slot.action, picker.choices()[index].action);
        assert_eq!(slot.scene, None);
    }
}

#[test]
fn first_layout_defaults_to_navigation_and_preserves_the_legacy_process_name() {
    let mut wheels = Wheels::default();
    wheels.wheels[0]
        .copy_layout_to_application(None, "chrome")
        .unwrap();
    let mut picker = Picker::new(&wheels.wheels[0], None, "Chrome".into(), false);
    assert!(!picker.has_layout());
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3]);
    picker.toggle(2);
    picker.toggle(7);
    let (mut proposed, id, process) = picker.proposal(&wheels, &[]).unwrap();
    let app = proposed.wheels[0].app_overrides.pop().unwrap();
    assert_eq!(id, wheels.wheels[0].id);
    assert_eq!(process, CHROME);
    assert_eq!(app.process, process);
    assert_choices(&picker, &app.slots, &[0, 1, 3, 7]);
    assert_eq!(proposed, wheels);
}

#[test]
fn only_an_exact_shared_action_blocks_append() {
    let wheels = existing();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert!(picker.has_layout());
    assert_eq!(picker.count(), 0);
    for (index, note) in [(5, "已有"), (4, "同名"), (6, "近似"), (8, "场景已有")] {
        assert_eq!(picker.reminder(&picker.choices()[index]), Some(note));
        picker.toggle(index);
    }
    assert_eq!(picker.count(), 3);
    let (mut proposed, id, process) = picker.proposal(&wheels, &[]).unwrap();
    assert_eq!(id, wheels.wheels[0].id);
    assert_eq!(process, "Chrome.EXE");
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[4, 6, 8]);
    assert_eq!(proposed, wheels);
}

#[test]
fn search_site_follows_each_target_without_checking_or_repositioning_a_slot() {
    let wheels = existing();
    let mut picker = Rc::new(Picker::new(&wheels.wheels[0], None, CHROME.into(), false));
    let shown = picker.clone();
    Rc::make_mut(&mut picker).set_search_site(SearchSite::GoogleHk);
    assert!(!Rc::ptr_eq(&shown, &picker));
    assert_eq!(shown.choices()[4].search_site(), Some(SearchSite::Google));
    let picker = Rc::make_mut(&mut picker);
    assert_eq!(picker.count(), 0);
    assert_eq!(picker.choices().len(), 12);
    let choice = &picker.choices()[4];
    assert_eq!(choice.search_site(), Some(SearchSite::GoogleHk));
    assert_eq!((choice.ring, choice.sector), (1, 0));
    assert_eq!(picker.reminder(choice), Some("同名"));
    picker.toggle(4);
    picker.separate = true;
    assert_eq!(picker.choices()[4].search_site(), Some(SearchSite::Google));
    assert!(!picker.picks()[4]);
    picker.toggle(4);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    assert_choices(picker, &fresh.app_overrides[0].slots, &[0, 1, 2, 3, 4]);
    assert_eq!(proposed, wheels);
    picker.separate = false;
    assert_eq!(
        picker.choices()[4].search_site(),
        Some(SearchSite::GoogleHk)
    );
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(picker, &added, &[4]);
    assert_eq!(proposed, wheels);
}

#[test]
fn changing_site_unchecks_only_an_exact_non_scene_duplicate() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[0].action = ActionSpec::Selection(SearchSite::Google.action());
    slots[3].action = ActionSpec::Selection(SearchSite::GoogleHk.action());
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.reminder(&picker.choices()[4]), Some("已有"));
    picker.set_search_site(SearchSite::GoogleHk);
    assert_eq!(picker.reminder(&picker.choices()[4]), Some("场景已有"));
    picker.toggle(4);
    assert_eq!(picker.count(), 1);
    picker.set_search_site(SearchSite::Google);
    assert_eq!(picker.count(), 0);
    assert!(picker.proposal(&wheels, &[]).is_err());
    picker.set_search_site(SearchSite::GoogleHk);
    assert!(!picker.picks()[4]);
    picker.toggle(4);
    picker.toggle(6);
    picker.set_search_site(SearchSite::Google);
    assert_eq!(picker.count(), 1);
    assert!(picker.picks()[6]);
}

#[test]
fn page_link_and_text_draft_are_distinct_and_switch_per_destination() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[0].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
    slots[3].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SavePageLink));
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    let choice = &picker.choices()[10];
    assert_eq!(choice.page_collection(), Some(Verb::SavePageLink));
    assert_eq!(picker.reminder(choice), Some("场景已有"));
    assert!(!picker.picks()[10]);
    picker.toggle(10);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[10]);
    assert_eq!(proposed, wheels);

    picker.set_page_collection(Verb::CollectPage);
    assert_eq!(picker.reminder(&picker.choices()[10]), Some("已有"));
    assert_eq!(picker.count(), 0);
    picker.separate = true;
    assert_eq!(
        picker.choices()[10].page_collection(),
        Some(Verb::SavePageLink)
    );
    picker.set_page_collection(Verb::CollectPage);
    assert!(!picker.picks()[10]);
    picker.toggle(10);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    let draft = &fresh.app_overrides[0].slots[4];
    assert_eq!(draft.label, Verb::CollectPage.wheel_label());
    assert_eq!(
        draft.action,
        ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage))
    );
    assert_eq!(proposed, wheels);
    picker.separate = false;
    assert_eq!(
        picker.choices()[10].page_collection(),
        Some(Verb::CollectPage)
    );
    assert_eq!(picker.count(), 0);
}

#[test]
fn switching_targets_preserves_picks_and_new_wheel_uses_no_source_actions_or_old_binding() {
    let mut wheels = existing();
    let mut other = Wheels::default().wheels.remove(0);
    other.id = "orbit-1".into();
    other.name = "Chrome · 精简".into();
    wheels.wheels.push(other);
    let mut binding = crate::settings::defaults().remove(0);
    binding.enabled = false;
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: "orbit-2".into(),
    });
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    picker.toggle(9);
    picker.separate = true;
    assert_eq!(picker.count(), 4);
    assert_eq!(picker.reminder(&picker.choices()[5]), None);
    for index in [0, 1, 2, 3, 5, 7] {
        picker.toggle(index);
    }
    picker.separate = false;
    assert!(picker.picks()[9]);
    assert_eq!(picker.count(), 1);
    picker.separate = true;
    let (mut proposed, id, process) = picker.proposal(&wheels, &[binding]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    assert_eq!(proposed, wheels);
    assert_eq!(id, "orbit-3");
    assert_eq!(fresh.id, id);
    assert_ne!(fresh.name, wheels.wheels[1].name);
    assert_eq!(fresh.slots, Wheels::default().wheels[0].slots);
    assert_eq!(fresh.app_overrides.len(), 1);
    assert_eq!(process, CHROME);
    assert_eq!(fresh.app_overrides[0].process, process);
    assert_choices(&picker, &fresh.app_overrides[0].slots, &[5, 7]);
}

#[test]
fn empty_selection_and_stale_or_missing_source_are_rejected() {
    let mut wheels = existing();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    picker.toggle(usize::MAX);
    picker.toggle(5);
    assert!(picker.proposal(&wheels, &[]).is_err());
    picker.toggle(6);
    wheels.wheels[0].app_overrides[1].slots[3].scene = None;
    for separate in [false, true] {
        picker.separate = separate;
        assert_eq!(picker.proposal(&wheels, &[]).unwrap_err(), CHANGED);
    }
    wheels.wheels.clear();
    assert_eq!(picker.proposal(&wheels, &[]).unwrap_err(), CHANGED);
}
