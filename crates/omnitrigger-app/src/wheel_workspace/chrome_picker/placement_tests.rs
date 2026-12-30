//! 只允许移动本次新增的动作，保存以用户最后看到的排位为准。
use super::*;
use crate::wheels::WheelPosition;

fn position(ring: u8, sector: u8, sectors: u8, half_step: bool) -> WheelPosition {
    WheelPosition {
        ring,
        sector,
        sectors,
        half_step,
    }
}

#[test]
fn cancel_move_to_empty_ring_save_and_reset() {
    let wheels = Wheels::default();
    let mut picker = Picker::new(&wheels.wheels[0], None, String::new(), false);
    let auto = picker.slots().unwrap();
    picker.pick_cell((0, 0)).unwrap();
    picker.pick_cell((0, 0)).unwrap();
    picker.pick_cell((0, 1)).unwrap();
    assert_eq!(picker.slots().unwrap(), auto);
    picker.pick_cell((2, 7)).unwrap();
    let mut preview = auto.clone();
    preview[1].position = Some(position(2, 7, 8, false));
    assert_eq!(picker.slots().unwrap(), preview);

    let (proposal, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let scratch = crate::wheels::tests::Scratch::new();
    scratch.save(&proposal).unwrap();
    let saved = Wheels::load(&scratch.bindings()).unwrap();
    let chrome = saved.wheels[0].override_for_process(Some(CHROME)).unwrap();
    assert_eq!(chrome.slots, preview);
    assert_eq!(saved.wheels[0].slots, wheels.wheels[0].slots);
    picker.reset_positions();
    assert_eq!(picker.slots().unwrap(), auto);
}

#[test]
fn swapping_additions_preserves_the_geometry_of_both_rings() {
    let wheels = Wheels::default();
    let mut picker = Picker::new(&wheels.wheels[0], None, String::new(), false);
    picker.toggle(4);
    let mut expected = picker.slots().unwrap();
    for (target, other) in [((0, 1), 1), ((1, 0), 4)] {
        let source = expected[0].position.unwrap();
        picker.pick_cell((source.ring, source.sector)).unwrap();
        picker.pick_cell(target).unwrap();
        expected[0].position = expected[other].position;
        expected[other].position = Some(source);
        assert_eq!(picker.slots().unwrap(), expected);
    }
}

#[test]
fn crowded_layout_keeps_a_manual_seat_while_other_choices_change() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.copy_layout_to_application(None, CHROME).unwrap();
    let mut locked = Vec::new();
    for (ring, sectors) in [(0, 8), (1, 16), (2, 8)] {
        for sector in 0..sectors {
            if ring == 1 && matches!(sector, 11 | 13 | 14 | 15) {
                continue;
            }
            locked.push(WheelSlot {
                position: Some(position(ring, sector, sectors, ring == 1)),
                ..wheel.slots[0].clone()
            });
        }
    }
    wheel.app_overrides[0].slots.clone_from(&locked);
    let mut picker = Picker::new(wheel, None, String::new(), false);
    picker.toggle(0);
    let current = picker.slots().unwrap()[28].position.unwrap();
    let target = if current.sector == 11 { 13 } else { 11 };
    picker.pick_cell((1, current.sector)).unwrap();
    picker.pick_cell((1, target)).unwrap();
    for index in 1..4 {
        picker.toggle(index);
        let slots = picker.slots().unwrap();
        assert_eq!(slots.len(), 29 + index);
        assert!(slots.starts_with(&locked));
        assert_eq!(slots[28].position, Some(position(1, target, 16, true)));
    }
    picker.toggle(4);
    assert!(picker.proposal(&wheels, &[]).is_err());
    picker.toggle(4);
    let (saved, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let slots = &saved.wheels[0].app_overrides[0].slots;
    assert_eq!(slots.len(), 32);
    assert_eq!(slots[28].position, Some(position(1, target, 16, true)));
    assert_eq!(wheels.wheels[0].app_overrides[0].slots, locked);
}

#[test]
fn invalid_or_reserved_targets_keep_the_selection_and_the_scene_ring_offset() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.copy_layout_to_application(None, CHROME).unwrap();
    let original = &mut wheel.app_overrides[0].slots;
    original.truncate(2);
    original[0].position = Some(position(0, 2, 8, false));
    original[1].position = Some(position(1, 12, 16, true));
    original[1].scene = Some("work".into());
    let mut picker = Picker::new(wheel, None, String::new(), false);
    picker.toggle(0);
    let mut expected = picker.slots().unwrap();
    let reserved = [(0, 2), (1, 12), (0, 8), (1, 16), (2, 8), (3, 0)];
    let view = picker.stage_view(expected.clone());
    assert_eq!(crate::wheel_workspace::view_geometry(&view)[1], (16, true));
    assert_eq!(
        view.slots.iter().find(|s| s.scene.is_some()).unwrap().label,
        "场景"
    );
    assert!(view.slots.iter().any(|s| s.label.starts_with('＋')));
    for cell in reserved {
        assert!(picker.pick_cell(cell).is_err());
    }
    picker.pick_cell((0, 0)).unwrap();
    for cell in reserved {
        assert!(picker.pick_cell(cell).is_err());
        assert_eq!(picker.slots().unwrap(), expected);
    }
    picker.pick_cell((1, 15)).unwrap();
    expected[2].position = Some(position(1, 15, 16, true));
    assert_eq!(picker.slots().unwrap(), expected);
    let (proposal, _, _) = picker.proposal(&wheels, &[]).unwrap();
    assert_eq!(proposal.wheels[0].app_overrides[0].slots, expected);
}
