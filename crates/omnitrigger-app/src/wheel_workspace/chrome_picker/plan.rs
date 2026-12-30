//! 在完整的应用布局上排位，场景格即使没有显示也占据方位。
use super::catalog::Choice;
use crate::{
    wheel_workspace::position_slots,
    wheels::{WheelPosition, WheelSlot},
};

const FULL: &str = "空位不足，请少选几个动作或先腾出位置。";

fn vacancies(
    slots: &[WheelSlot],
    inner_sectors: u8,
    needed: usize,
) -> Result<Vec<WheelPosition>, String> {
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
    let mut layout = [
        geometry[0].unwrap_or((inner_sectors, false)),
        geometry[1].unwrap_or((8, false)),
        geometry[2].unwrap_or((8, false)),
    ];
    // 同一方位的多个场景只占一个位置。仅当确实放不下时，从外到内扩展空圈。
    let occupied = taken.iter().flatten().filter(|&&used| used).count();
    let mut available = layout.iter().map(|&(n, _)| usize::from(n)).sum::<usize>() - occupied;
    for (ring, (sectors, _)) in layout.iter_mut().enumerate().rev() {
        if available >= needed {
            break;
        }
        if geometry[ring].is_none() {
            available += usize::from(16 - *sectors);
            *sectors = 16;
        }
    }
    if available < needed {
        return Err(FULL.into());
    }
    let mut free = Vec::with_capacity(available);
    for (ring, (sectors, half_step)) in layout.into_iter().enumerate() {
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
fn priority(choice: &Choice, position: WheelPosition, history_ring: u8) -> (bool, u32, u8, bool) {
    let ring = if choice.ring == 2 {
        history_ring
    } else {
        choice.ring
    };
    let n = u32::from(position.sectors);
    let target = u32::from(choice.sector) * if choice.ring == 0 { 2 } else { 1 };
    let actual = u32::from(position.sector) * 8 + u32::from(position.half_step) * 4;
    let clockwise = (actual + (8 - target) * n) % (8 * n);
    // 以八分之一圈为单位，分母至多 16，放大 16² 后取整不会合并两个不同的夹角。
    let distance = clockwise.min(8 * n - clockwise) * 256 / n;
    (
        position.ring != ring,
        distance,
        (position.ring + 3 - ring) % 3,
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
        if choice.ring > 2 || choice.sector >= sectors {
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
    // 常用项沿用八等分的方向。没有中圈时向内收一圈，单独新建时直接使用内圈。
    let history_ring = if slots.is_empty() && pending.iter().all(|(c, _)| c.ring == 2) {
        0
    } else if pending.iter().any(|(c, _)| c.ring == 1)
        || slots
            .iter()
            .any(|slot| slot.position.is_some_and(|p| p.ring > 0))
    {
        2
    } else {
        1
    };
    let inner_sectors = if slots.is_empty() && history_ring != 0 {
        4
    } else {
        8
    };
    let mut free = vacancies(&slots, inner_sectors, pending.len())?;
    // 每次取所有待排动作中最合适的一对，避免先遇到的冲突抢走其他动作的原位。
    for _ in 0..pending.len() {
        let (_, item, seat) = pending
            .iter()
            .enumerate()
            .filter(|(_, (_, p))| p.is_none())
            .flat_map(|(i, (choice, _))| {
                free.iter()
                    .enumerate()
                    .map(move |(j, &p)| (priority(choice, p, history_ring), i, j))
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
    use super::super::catalog::{choices, history_choices};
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
    fn history_uses_the_next_ring_without_moving_navigation_or_page_actions() {
        let catalog = choices();
        for (base, ring) in [(0, 0), (4, 1), (12, 2)] {
            let mut selected = vec![false; catalog.len()];
            selected[..base].fill(true);
            let original = arrange(&[], &catalog, &selected).unwrap();
            selected[12..14].fill(true);
            let result = arrange(&[], &catalog, &selected).unwrap();
            assert_eq!(&result[..base], original.as_slice());
            assert_eq!(result[base].position, fixed(ring, 3, 8).position);
            assert_eq!(result[base + 1].position, fixed(ring, 4, 8).position);
            assert_eq!(
                arrange(&original, &history_choices(), &[true; 2]).unwrap(),
                result
            );
        }
    }

    #[test]
    fn eight_common_actions_fit_together_and_keep_their_directions_in_a_subset() {
        let catalog = choices();
        for (base, ring) in [(0, 0), (4, 1), (12, 2)] {
            let mut selected = vec![false; catalog.len()];
            selected[..base].fill(true);
            selected[12..20].fill(true);
            let all = arrange(&[], &catalog, &selected).unwrap();
            for (i, slot) in all[base..].iter().enumerate() {
                assert_eq!(
                    slot.position,
                    fixed(ring, catalog[12 + i].sector, 8).position
                );
            }
            selected[12..20].fill(false);
            selected[15] = true;
            selected[16] = true;
            let subset = arrange(&[], &catalog, &selected).unwrap();
            assert_eq!(&subset[..base], &all[..base]);
            assert_eq!(&subset[base..], &all[base + 3..base + 5]);
        }
    }

    #[test]
    fn all_twenty_six_fit_without_rotating_the_first_twenty() {
        let catalog = choices();
        let original = arrange(&[], &catalog[..20], &[true; 20]).unwrap();
        let all = arrange(&[], &catalog, &[true; 26]).unwrap();
        assert_eq!(all.len(), 26);
        assert_eq!(&all[..12], &original[..12]);
        for (slot, previous) in all[12..20].iter().zip(&original[12..]) {
            let old = previous.position.unwrap();
            assert_eq!(slot.position, fixed(2, old.sector * 2, 16).position);
            assert_eq!(slot.action, previous.action);
        }
        let only = arrange(&[], &catalog[20..], &[true; 6]).unwrap();
        for (sector, (slot, added)) in (0..6).zip(only.iter().zip(&all[20..])) {
            assert_eq!(slot.position, fixed(0, sector, 8).position);
            assert_eq!(added.position, fixed(2, sector * 2 + 1, 16).position);
            assert_eq!(added.action, slot.action);
        }
        assert_eq!(arrange(&all, &catalog, &[true; 26]).unwrap(), all);
        // 已经保存的三圈都不能再改分区，不能只补其中几个动作。
        assert_eq!(arrange(&original, &catalog, &[true; 26]).unwrap_err(), FULL);
    }

    #[test]
    fn shared_scene_seats_count_once_and_existing_half_steps_stay_locked() {
        let catalog = choices();
        let inner = fixed(0, 2, 4);
        let mut overlay = inner.clone();
        overlay.scene = Some("work".into());
        let mut middle = fixed(1, 5, 8);
        middle.scene = Some("work".into());
        middle.position.as_mut().unwrap().half_step = true;
        let existing = [inner, overlay, middle];
        for (count, outer) in [(18, 8), (26, 16)] {
            let slots = arrange(&existing, &catalog[..count], &[true; 26][..count]).unwrap();
            assert_eq!(slots[..3], existing);
            let mut used = std::collections::HashSet::from([(0, 2), (1, 5)]);
            for slot in &slots[3..] {
                let p = slot.position.unwrap();
                assert!(used.insert((p.ring, p.sector)));
                assert_eq!(p.sectors, [4, 8, outer][usize::from(p.ring)]);
                assert_eq!(p.half_step, p.ring == 1);
            }
            assert_eq!(used.len(), count + 2);
        }
    }

    #[test]
    fn occupied_outer_ring_expands_only_as_many_empty_rings_as_needed() {
        let catalog = choices();
        let outer = [fixed(2, 0, 3), fixed(2, 1, 3)];
        for (existing, inner) in [(&outer[..1], 8), (&outer[..], 16)] {
            let slots = arrange(existing, &catalog, &[true; 26]).unwrap();
            assert_eq!(&slots[..existing.len()], existing);
            for slot in slots {
                let p = slot.position.unwrap();
                assert_eq!(p.sectors, [inner, 16, 3][usize::from(p.ring)]);
            }
        }
    }

    #[test]
    fn history_respects_outer_scene_positions_and_renamed_ordinary_duplicates() {
        let history = history_choices();
        let mut scene = fixed(2, 3, 8);
        scene.action = history[0].action.clone();
        scene.scene = Some("work".into());
        scene.position.as_mut().unwrap().half_step = true;
        let existing = [fixed(0, 2, 4), fixed(1, 0, 8), scene];
        let mut result = arrange(&existing, &history, &[true; 2]).unwrap();
        assert_eq!(result.len(), 5);
        assert_eq!(result[..3], existing);
        for (slot, sector) in result[3..].iter().zip([2, 4]) {
            assert_eq!(slot.scene, None);
            assert_eq!(
                slot.position,
                Some(WheelPosition {
                    ring: 2,
                    sector,
                    sectors: 8,
                    half_step: true,
                })
            );
        }
        result[3].label = "自定名称".into();
        assert_eq!(arrange(&result, &history, &[true; 2]).unwrap(), result);
    }

    #[test]
    fn outer_choices_require_valid_coordinates_and_enough_space_for_both() {
        for invalid in [choice(3, 0), choice(2, 8)] {
            assert!(arrange(&[], &[invalid], &[true]).is_err());
        }
        let existing: Vec<_> = (0..3)
            .flat_map(|ring| (0..8).map(move |sector| fixed(ring, sector, 8)))
            .take(23)
            .collect();
        assert_eq!(
            arrange(&existing, &history_choices(), &[true; 2]).unwrap_err(),
            FULL
        );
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
