//! 落盘前从原布局检查运行中的格子。删除或重插其他格子后，数组下标可能已变化。
use crate::{
    wheel_scenes::WheelSlotKey,
    wheels::{WheelPosition, WheelSlot, Wheels},
};
use std::collections::HashMap;

// 与 position_slots 的均分转固定规则一致。圈的格数和半格偏移也决定实际方向。
fn location(slots: &[WheelSlot], index: usize) -> (u8, u8, u8, bool, Option<&str>) {
    let slot = &slots[index];
    let p = slot.position.unwrap_or(WheelPosition {
        ring: 0,
        sector: index as u8,
        sectors: slots.len() as u8,
        half_step: false,
    });
    (
        p.ring,
        p.sector,
        p.sectors,
        p.half_step,
        slot.scene.as_deref(),
    )
}

pub(super) fn check(
    before: &Wheels,
    after: &Wheels,
    running: impl Fn(&WheelSlotKey) -> bool,
) -> Result<(), String> {
    for wheel in &before.wheels {
        let updated = after.wheels.iter().find(|item| item.id == wheel.id);
        if updated == Some(wheel) {
            continue;
        }
        let layouts = std::iter::once((None, &wheel.slots)).chain(
            wheel
                .app_overrides
                .iter()
                .map(|app| (Some(app.process.as_str()), &app.slots)),
        );
        for (app, original) in layouts {
            let current = match app {
                None => updated.map(|w| &w.slots),
                Some(_) => updated
                    .and_then(|w| w.override_for_process(app))
                    .map(|a| &a.slots),
            }
            .map_or(&[][..], Vec::as_slice);
            if original.as_slice() == current {
                continue;
            }
            let cells: HashMap<_, _> = current
                .iter()
                .enumerate()
                .map(|(i, slot)| (location(current, i), slot))
                .collect();
            for (index, old) in original.iter().enumerate() {
                let unchanged = cells
                    .get(&location(original, index))
                    .is_some_and(|new| new.label == old.label && new.action == old.action);
                if !unchanged && running(&WheelSlotKey::new(wheel, app, index)) {
                    return Err(format!(
                        "「{}」仍在执行，整组未保存。请稍后重试。",
                        old.label
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{wheel_workspace::position_slots, ActionSpec};

    #[test]
    fn clearing_middle_and_last_slots_keeps_shifted_actions_running_even_after_undo() {
        let mut before = Wheels::default();
        position_slots(&mut before.wheels[0].slots);
        let mut after = before.clone();
        after.wheels[0].slots.remove(3);
        after.wheels[0].slots.remove(1);
        for index in 0..4 {
            let key = WheelSlotKey::new(&before.wheels[0], None, index);
            assert_eq!(
                check(&before, &after, |k| k == &key).is_err(),
                matches!(index, 1 | 3)
            );
        }
        check(&after, &before, |_| true).unwrap();
        after.wheels[0].slots[1].action = ActionSpec::Notification;
        assert!(check(&before, &after, |k| k.source_index == 2).is_err());
    }

    #[test]
    fn overlapping_scenes_and_identical_actions_are_separate_in_each_layout() {
        let mut before = Wheels::default();
        let wheel = &mut before.wheels[0];
        position_slots(&mut wheel.slots);
        wheel.slots.push(WheelSlot {
            scene: Some("work".into()),
            ..wheel.slots[0].clone()
        });
        wheel
            .copy_layout_to_application(None, "Chrome.EXE")
            .unwrap();
        let mut after = before.clone();
        let app = &mut after.wheels[0].app_overrides[0];
        app.process = "chrome.exe".into();
        app.slots.remove(0);
        let busy = WheelSlotKey::new(&before.wheels[0], Some("CHROME.EXE"), 0);
        assert!(check(&before, &after, |k| k == &busy).is_err());
        check(&before, &after, |k| k != &busy).unwrap();
        check(&after, &before, |_| true).unwrap();

        let mut changed = before.clone();
        changed.wheels[0].app_overrides[0].slots[4].scene = Some("other".into());
        assert!(check(&before, &changed, |k| k.source_index == 4).is_err());
        check(&before, &changed, |k| k.source_index == 0).unwrap();
    }

    #[test]
    fn implicit_slots_keep_their_original_indices_and_can_be_made_explicit() {
        let before = Wheels::default();
        let mut after = before.clone();
        after.wheels[0].slots[3].action = ActionSpec::Notification;
        check(&before, &after, |k| k.source_index != 3).unwrap();
        assert!(check(&before, &after, |k| k.source_index == 3).is_err());
        let mut fixed = before.clone();
        position_slots(&mut fixed.wheels[0].slots);
        check(&before, &fixed, |_| true).unwrap();
        check(&fixed, &before, |_| true).unwrap();
        for slot in &mut fixed.wheels[0].slots {
            slot.position.as_mut().unwrap().half_step = true;
        }
        assert!(check(&before, &fixed, |_| true).is_err());
    }

    #[test]
    fn a_deleted_layout_cannot_borrow_identical_slots_from_another_wheel_or_app() {
        let mut before = Wheels::default();
        let mut extra = before.wheels[0].clone();
        extra.id = "extra".into();
        extra.copy_layout_to_application(None, "one.exe").unwrap();
        extra.copy_layout_to_application(None, "two.exe").unwrap();
        let key = WheelSlotKey::new(&extra, Some("two.exe"), 3);
        before.wheels.push(extra);
        let mut after = before.clone();
        after.wheels.reverse();
        after.wheels[0].app_overrides.reverse();
        check(&before, &after, |_| true).unwrap();
        after.wheels[0].app_overrides.remove(0);
        assert!(check(&before, &after, |k| k == &key).is_err());
        after.wheels.remove(0);
        assert!(check(&before, &after, |k| k == &key).is_err());
    }
}
