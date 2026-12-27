//! 在完整的应用布局上排位，场景格即使没有显示也占据方位。
use super::catalog::Choice;
use crate::{
    wheel_workspace::position_slots,
    wheels::{WheelPosition, WheelSlot},
};

const FULL: &str = "空位不足，请少选几个动作或先腾出位置。";

fn vacancies(slots: &[WheelSlot]) -> Result<Vec<WheelPosition>, String> {
    let mut geometry = [None; 3];
    let mut taken = [[false; 16]; 3];
    for slot in slots {
        let p = slot.position.ok_or("原布局的方位不完整。")?;
        let ring = usize::from(p.ring);
        let shape = (p.sectors, p.half_step);
        // 旧版单格均分布局仍能保留，它所在的圈没有可用空位。
        if ring >= 3
            || !(1..=16).contains(&p.sectors)
            || p.sector >= p.sectors
            || geometry[ring]
                .replace(shape)
                .is_some_and(|old| old != shape)
        {
            return Err("原布局的分区或方位不一致。".into());
        }
        taken[ring][usize::from(p.sector)] = true;
    }
    let mut free = Vec::new();
    for (ring, shape) in geometry.into_iter().enumerate() {
        let default = if slots.is_empty() && ring == 0 { 4 } else { 8 };
        let (sectors, half_step) = shape.unwrap_or((default, false));
        for sector in 0..sectors {
            if !taken[ring][usize::from(sector)] {
                free.push(WheelPosition {
                    ring: ring as u8,
                    sector,
                    sectors,
                    half_step,
                });
            }
        }
    }
    Ok(free)
}

// 优先同圈，再比较与预设方向的最短夹角。平局时依次向外换圈、顺时针取位。
fn priority(choice: &Choice, position: WheelPosition) -> (bool, u32, u8, bool) {
    let n = u32::from(position.sectors);
    let target = u32::from(choice.sector) * if choice.ring == 0 { 2 } else { 1 };
    let actual = u32::from(position.sector) * 8 + u32::from(position.half_step) * 4;
    let clockwise = (actual + (8 - target) * n) % (8 * n);
    // 以八分之一圈为单位，分母至多 16，放大 16² 后取整不会合并两个不同的夹角。
    let distance = clockwise.min(8 * n - clockwise) * 256 / n;
    (
        position.ring != choice.ring,
        distance,
        (position.ring + 3 - choice.ring) % 3,
        clockwise > 4 * n,
    )
}

pub(super) fn arrange(
    existing: &[WheelSlot],
    choices: &[Choice],
    selected: &[bool],
) -> Result<Vec<WheelSlot>, String> {
    if choices.len() != selected.len() {
        return Err("候选动作已变化，请重新选择。".into());
    }
    let mut pending: Vec<(&Choice, Option<WheelPosition>)> = Vec::new();
    for (choice, &checked) in choices.iter().zip(selected) {
        if !checked
            || existing
                .iter()
                .any(|s| s.scene.is_none() && s.action == choice.action)
            || pending
                .iter()
                .any(|(other, _)| other.action == choice.action)
        {
            continue;
        }
        let sectors = if choice.ring == 0 { 4 } else { 8 };
        if choice.ring > 1 || choice.sector >= sectors {
            return Err("候选动作的方位无效。".into());
        }
        pending.push((choice, None));
    }
    if pending.is_empty() {
        return Ok(existing.to_vec());
    }
    if existing.len() + pending.len() > 192 {
        return Err("加上场景格将超过 192 格，请减少勾选。".into());
    }
    if existing.iter().filter(|s| s.scene.is_none()).count() + pending.len() > 48 {
        return Err("普通格将超过 48 格，请减少勾选。".into());
    }
    let mut slots = existing.to_vec();
    position_slots(&mut slots);
    let mut free = vacancies(&slots)?;
    // 每次取所有待排动作中最合适的一对，避免先遇到的冲突抢走其他动作的原位。
    for _ in 0..pending.len() {
        let (_, item, seat) = pending
            .iter()
            .enumerate()
            .filter(|(_, (_, p))| p.is_none())
            .flat_map(|(i, (choice, _))| {
                free.iter()
                    .enumerate()
                    .map(move |(j, &p)| (priority(choice, p), i, j))
            })
            .min()
            .ok_or(FULL)?;
        pending[item].1 = Some(free.swap_remove(seat));
    }
    for (choice, position) in pending {
        slots.push(WheelSlot {
            label: choice.label.into(),
            action: choice.action.clone(),
            position,
            scene: None,
        });
    }
    Ok(slots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::CommandAction, ActionSpec};

    fn choice(ring: u8, sector: u8) -> Choice {
        Choice {
            label: "同名",
            action: ActionSpec::Command(CommandAction {
                program: "example.exe".into(),
                args: vec![format!("{ring}-{sector}")],
                working_directory: None,
            }),
            group: "测试",
            hint: "",
            ring,
            sector,
        }
    }

    fn fixed(ring: u8, sector: u8, sectors: u8) -> WheelSlot {
        WheelSlot {
            label: "同名".into(),
            action: ActionSpec::Notification,
            position: Some(WheelPosition {
                ring,
                sector,
                sectors,
                half_step: false,
            }),
            scene: None,
        }
    }

    #[test]
    fn new_layout_keeps_catalog_directions_even_when_only_some_are_checked() {
        let choices = [choice(0, 1), choice(0, 3), choice(1, 7)];
        let both = arrange(&[], &choices, &[false, true, true]).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].position, fixed(0, 3, 4).position);
        assert_eq!(both[1].position, fixed(1, 7, 8).position);
        assert_eq!(
            arrange(&[], &choices, &[false, false, true]).unwrap(),
            both[1..]
        );
        assert!(arrange(&[], &choices, &[false; 3]).unwrap().is_empty());
        assert!(arrange(&[], &choices, &[true]).is_err());
    }

    #[test]
    fn legacy_positions_are_locked_only_when_a_distinct_action_is_added() {
        let choices = [choice(0, 0), choice(0, 1)];
        let old = WheelSlot {
            label: "已改名".into(),
            action: choices[0].action.clone(),
            position: None,
            scene: None,
        };
        let existing = [
            old.clone(),
            WheelSlot {
                label: "同名".into(),
                ..old
            },
        ];
        for selected in [[false, false], [true, false]] {
            assert_eq!(arrange(&existing, &choices, &selected).unwrap(), existing);
        }
        let result = arrange(&existing, &choices, &[true; 2]).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].position, fixed(0, 0, 2).position);
        assert_eq!(result[1].position, fixed(0, 1, 2).position);
        assert_eq!(result[2].position, fixed(1, 2, 8).position);
        assert_eq!(result[2].action, choices[1].action);
        assert_eq!(arrange(&result, &choices, &[true; 2]).unwrap(), result);
    }

    #[test]
    fn displaced_choices_do_not_take_another_choices_exact_direction() {
        let existing = [fixed(0, 0, 4), fixed(0, 3, 4)];
        let choices = [choice(0, 0), choice(0, 1), choice(1, 0)];
        let result = arrange(&existing, &choices, &[true; 3]).unwrap();
        assert_eq!(result[..2], existing);
        assert_eq!(result[2].position, fixed(0, 2, 4).position);
        assert_eq!(result[3].position, fixed(0, 1, 4).position);
        assert_eq!(result[4].position, fixed(1, 0, 8).position);
        for (slot, choice) in result[2..].iter().zip(&choices) {
            assert_eq!(slot.action, choice.action);
        }
    }

    #[test]
    fn scene_only_ring_reserves_the_direction_and_preserves_its_half_step() {
        let choices = [choice(1, 0)];
        let mut scene = fixed(1, 0, 6);
        scene.scene = Some("work".into());
        scene.action = choices[0].action.clone();
        scene.position.as_mut().unwrap().half_step = true;
        let existing = [scene, fixed(0, 3, 4)];
        let result = arrange(&existing, &choices, &[true]).unwrap();
        assert_eq!(result[..2], existing);
        assert_eq!(
            result[2].position,
            Some(WheelPosition {
                ring: 1,
                sector: 5,
                sectors: 6,
                half_step: true
            })
        );
        assert_eq!(result[2].scene, None);
    }

    #[test]
    fn no_partial_result_when_directions_or_slot_limits_run_out() {
        let choices = [choice(0, 0), choice(0, 1)];
        for sectors in [2, 16] {
            let mut almost_full: Vec<_> = (0..3)
                .flat_map(|ring| (0..sectors).map(move |sector| fixed(ring, sector, sectors)))
                .collect();
            let last = almost_full.pop().unwrap();
            assert!(arrange(&almost_full, &choices, &[true; 2]).is_err());
            let full = arrange(&almost_full, &choices, &[true, false]).unwrap();
            assert_eq!(full.last().unwrap().position, last.position);
            assert!(arrange(&full, &choices, &[false, true]).is_err());
        }
        let mut many = vec![fixed(0, 0, 4)];
        many.extend((0..190).map(|i| WheelSlot {
            scene: Some(format!("scene-{i}")),
            ..fixed(0, 0, 4)
        }));
        assert_eq!(arrange(&many, &choices, &[true, false]).unwrap().len(), 192);
        assert!(arrange(&many, &choices, &[true; 2]).is_err());
    }
}
