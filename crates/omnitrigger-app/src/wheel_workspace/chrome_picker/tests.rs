use super::*;
use crate::{
    selection_actions::SelectionAction, wheel_workspace::position_slots, wheels::WheelActionRef,
};

impl Workspace {
    pub(crate) fn check_chrome_history_picker(
        &mut self,
        wheel: &WheelDefinition,
        cx: &mut Context<Self>,
    ) {
        assert!(!self.test_data && !self.browser_connector_ui.installed());
        let mut picker = Picker::new(wheel, None, CHROME.into(), false);
        for index in [12, 13] {
            assert!(self
                .can_choose_chrome_action(&picker.choices()[index])
                .is_ok());
            self.test_data = true;
            assert!(self
                .can_choose_chrome_action(&picker.choices()[index])
                .is_err());
            self.test_data = false;
            picker.toggle(index);
        }
        let extra = history_additions(wheel);
        let slots = picker.slots().unwrap();
        assert_eq!(slots[picker.original().len()..], extra);
        drop(self.render_chrome_picker(&Rc::new(picker), 340., cx));
    }
}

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

#[test]
fn home_supplement_requires_a_live_chrome_trigger_outside_the_global_exclusions() {
    use omnitrigger_core::{ExcludedApplications, ProcessScope};
    let mut bindings = crate::settings::defaults();
    bindings.truncate(1);
    bindings[0].enabled = true;
    bindings[0].action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: "test".into(),
    });
    bindings[0].spec.process_scope = ProcessScope::default();
    let none = ExcludedApplications::default();
    let blocked = ExcludedApplications::new(vec!["CHROME".into()]).unwrap();
    assert_eq!(
        history_trigger(&bindings, &none, "test"),
        Some(&bindings[0])
    );
    assert!(history_trigger(&bindings, &none, "other").is_none());
    assert!(history_trigger(&bindings, &blocked, "test").is_none());
    bindings[0].spec.process_scope.allow = vec!["code.exe".into()];
    assert!(history_trigger(&bindings, &none, "test").is_none());
    bindings[0].spec.process_scope.allow = vec!["chrome.exe".into()];
    assert!(history_trigger(&bindings, &none, "test").is_some());
    bindings[0].enabled = false;
    assert!(history_trigger(&bindings, &none, "test").is_none());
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
fn common_actions_display_after_navigation_and_keep_the_original_picker_indices() {
    let wheels = Wheels::default();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    let groups = ui::display_groups(picker.choices());
    let order: Vec<_> = groups
        .iter()
        .flat_map(|(start, items)| *start..*start + items.len())
        .collect();
    assert_eq!(order, [0, 1, 2, 3, 12, 13, 4, 5, 6, 7, 8, 9, 10, 11]);
    let (start, common) = groups[1];
    assert_eq!(common.len(), 2);
    for (choice, verb) in common.iter().zip([Verb::FileMenu, Verb::ClipToggle]) {
        assert_eq!(
            choice.action,
            ActionSpec::Plugin(PluginActionRef::eaclip(verb))
        );
    }
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3]);
    picker.toggle(start);
    picker.toggle(10);
    picker.set_page_collection(Verb::CollectPage);
    picker.set_search_site(SearchSite::GoogleHk);
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3, 10, 12]);
    picker.separate = true;
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3]);
    picker.toggle(start + 1);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    assert_choices(&picker, &fresh.app_overrides[0].slots, &[0, 1, 2, 3, 13]);
    assert_eq!(proposed, wheels);
    picker.separate = false;
    assert_eq!(
        picker.choices()[10].page_collection(),
        Some(Verb::CollectPage)
    );
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3, 10, 12]);
}

#[test]
fn common_actions_leave_same_named_external_slots_and_scene_overrides_in_place() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    for (slot, name) in slots.iter_mut().zip(["文件菜单", "剪贴板"]) {
        slot.label = name.into();
        slot.action = ActionSpec::External(crate::external_action::ExternalAction {
            provider: "原调用".into(),
            command: crate::execution::CommandAction {
                program: r"C:\Synthetic\Legacy.exe".into(),
                args: vec![name.into()],
                working_directory: None,
            },
            disabled_reason: None,
        });
    }
    // 首页跳过同名旧调用。只有编辑器明确勾选后才可并排添加。
    assert!(history_additions(&wheels.wheels[0]).is_empty());
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.count(), 0);
    for index in [12, 13] {
        assert_eq!(picker.reminder(&picker.choices()[index]), Some("同名"));
        picker.toggle(index);
    }
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[12, 13]);
    assert_eq!(proposed, wheels);

    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[2].action = added[0].action.clone();
    slots[3].action = added[1].action.clone();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.reminder(&picker.choices()[12]), Some("已有"));
    assert_eq!(picker.reminder(&picker.choices()[13]), Some("场景已有"));
    picker.toggle(12);
    picker.toggle(13);
    assert_eq!(picker.count(), 1);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[13]);
    assert_eq!(proposed, wheels);
}

#[test]
fn home_skips_renamed_and_scene_actions_and_the_old_history_script() {
    let mut wheel = existing().wheels.remove(0);
    let [menu, clip] = catalog::history_choices();
    let added = history_additions(&wheel);
    assert_eq!(added.len(), 2);
    wheel.app_overrides[1].slots[3].action = clip.action;
    let added = history_additions(&wheel);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].action, menu.action);
    wheel.app_overrides[1].slots[0].action = menu.action;
    assert!(history_additions(&wheel).is_empty());

    wheel.app_overrides[1].slots[3].action = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
        package_id: "examples.n10-rust".into(),
        action_id: "toggle".into(),
        action_version: 1,
        input: serde_json::json!({"profile":"other"}),
    });
    assert!(history_additions(&wheel).is_empty());
    wheel.app_overrides[1].slots[3].action = ActionSpec::Notification;
    for label in [" 剪贴板历史 ", "切换剪贴板历史"] {
        wheel.app_overrides[1].slots[3].label = label.into();
        assert!(history_additions(&wheel).is_empty());
    }
}

#[test]
fn home_requires_an_explicit_chrome_layout_and_room_for_every_missing_action() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.copy_layout_to_application(None, "chrome").unwrap();
    position_slots(&mut wheel.app_overrides[0].slots);
    assert!(history_additions(&wheel).is_empty());
    wheel.copy_layout_to_application(None, CHROME).unwrap();
    assert!(history_additions(&wheel).is_empty());

    // 三圈各两格，最后一个空位放不下两项。
    wheel.app_overrides[1].slots = (0u8..5)
        .map(|i| WheelSlot {
            position: Some(crate::wheels::WheelPosition {
                ring: i / 2,
                sector: i % 2,
                sectors: 2,
                half_step: false,
            }),
            ..wheel.slots[0].clone()
        })
        .collect();
    wheel.validate().unwrap();
    assert!(history_additions(&wheel).is_empty());
    let [menu, clip] = catalog::history_choices();
    wheel.app_overrides[1].slots[0].action = menu.action;
    let added = history_additions(&wheel);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].action, clip.action);
    wheel.app_overrides[1].slots.extend(added);
    wheel.validate().unwrap();
    assert!(history_additions(&wheel).is_empty());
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
    assert_eq!(picker.choices().len(), 14);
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
