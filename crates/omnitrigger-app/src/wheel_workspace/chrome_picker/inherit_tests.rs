//! 快搜进入后再选择沿用通用格。预览与最终写入的 Chrome 布局必须相同。
use super::*;
use crate::{wheel_workspace::position_slots, wheels::WheelPosition};

fn requested(wheel: &WheelDefinition) -> Picker {
    let mut picker = Picker::new(wheel, None, CHROME.into(), false);
    picker
        .preselect_eaclip(&[Verb::FileMenu, Verb::ClipToggle], |_| Ok(()))
        .unwrap();
    picker
}

#[test]
fn first_chrome_layout_inherits_every_position_and_scene_only_when_requested() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    position_slots(&mut wheel.slots);
    wheel.slots[2].scene = Some("work".into());
    wheel.copy_layout_to_application(None, "code.exe").unwrap();
    let mut picker = requested(wheel);
    let fresh = picker.slots().unwrap();
    assert_eq!(fresh.len(), 2);
    picker.set_inherit(true);
    assert!(picker.inheriting());
    let preview = picker.slots().unwrap();
    assert!(preview.starts_with(&wheel.slots));
    let added = &preview[wheel.slots.len()..];
    assert_eq!(added.len(), 2);
    for (slot, choice) in added.iter().zip(catalog::history_choices()) {
        assert_eq!(slot.action, choice.action);
        assert!(slot.scene.is_none() && slot.position.is_some());
    }
    let (mut proposed, id, process) = picker.proposal(&wheels, &[]).unwrap();
    assert_eq!(id, wheels.wheels[0].id);
    assert_eq!(process, CHROME);
    assert_eq!(
        proposed.wheels[0].app_overrides.pop().unwrap().slots,
        preview
    );
    assert_eq!(proposed, wheels);

    picker.separate = true;
    picker.set_inherit(true);
    assert!(!picker.inheriting());
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let independent = proposed.wheels.pop().unwrap();
    assert_eq!(independent.app_overrides[0].slots, fresh);
    assert_eq!(proposed, wheels);
    picker.separate = false;
    picker.set_inherit(false);
    assert_eq!(picker.slots().unwrap(), fresh);
}

#[test]
fn renamed_common_actions_deduplicate_but_scene_only_actions_can_be_added() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    let [menu, clip] = catalog::history_choices();
    wheel.slots[0].action = menu.action;
    wheel.slots[0].label = "我的文件".into();
    wheel.slots[1].action = clip.action.clone();
    wheel.slots[1].scene = Some("work".into());
    position_slots(&mut wheel.slots);
    let mut picker = requested(wheel);
    picker.set_inherit(true);
    assert_eq!(picker.count(), 1);
    let slots = picker.slots().unwrap();
    assert!(slots.starts_with(&wheel.slots));
    assert_eq!(slots.len(), wheel.slots.len() + 1);
    assert_eq!(slots.last().unwrap().action, clip.action);
    assert!(slots.last().unwrap().scene.is_none());
    picker.set_inherit(false);
    assert_eq!(picker.count(), 2);
}

#[test]
fn an_existing_chrome_layout_never_borrows_slots_from_the_common_layout() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    wheel.app_overrides[0].slots[0].label = "Chrome 专用".into();
    let mut picker = requested(wheel);
    let preview = picker.slots().unwrap();
    picker.set_inherit(true);
    assert!(!picker.inheriting());
    assert_eq!(picker.slots().unwrap(), preview);
    assert_eq!(preview[0].label, "Chrome 专用");
}

#[test]
fn copied_layout_saves_exactly_the_preview_and_leaves_the_common_layout_untouched() {
    let wheels = Wheels::default();
    let mut picker = requested(&wheels.wheels[0]);
    picker.set_inherit(true);
    let preview = picker.slots().unwrap();
    let (proposal, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let scratch = crate::wheels::tests::Scratch::new();
    scratch.save(&proposal).unwrap();
    let saved = Wheels::load(&scratch.bindings()).unwrap();
    assert_eq!(saved.wheels[0].slots, wheels.wheels[0].slots);
    let layout = saved.wheels[0].override_for_process(Some(CHROME)).unwrap();
    assert_eq!(layout.slots, preview);
    assert_eq!(preview.len(), wheels.wheels[0].slots.len() + 2);
    assert!(history_additions(&saved.wheels[0]).is_empty());

    let mut common = wheels.clone();
    common.wheels[0].slots = preview;
    let mut duplicate = requested(&common.wheels[0]);
    duplicate.set_inherit(true);
    assert_eq!(duplicate.count(), 0);
    assert!(duplicate.proposal(&common, &[]).is_err());
    duplicate.set_inherit(false);
    assert_eq!(duplicate.count(), 2);
}

#[test]
fn one_free_slot_cannot_accept_half_of_a_two_action_request() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.slots = (0u8..5)
        .map(|i| WheelSlot {
            position: Some(WheelPosition {
                ring: i / 2,
                sector: i % 2,
                sectors: 2,
                half_step: false,
            }),
            ..wheel.slots[0].clone()
        })
        .collect();
    wheel.validate().unwrap();
    let mut picker = requested(wheel);
    picker.set_inherit(true);
    assert!(picker.slots().is_err());
    assert!(picker.proposal(&wheels, &[]).is_err());
    picker.set_inherit(false);
    assert_eq!(picker.slots().unwrap().len(), 2);
}
