//! 比较完整布局，包含应用编辑视图中未显示的场景格。下标始终指向原始槽位。
use crate::wheels::WheelSlot;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub(super) before: Option<usize>,
    pub(super) after: Option<usize>,
}

// 同一布局内，场景、圈号和方位编号共同唯一。均分布局按内圈原序号对应。
fn cell(index: usize, slot: &WheelSlot) -> (Option<&str>, u8, usize) {
    let (ring, sector) = slot
        .position
        .map_or((0, index), |p| (p.ring, usize::from(p.sector)));
    (slot.scene.as_deref(), ring, sector)
}

/// 先按新布局顺序列出新增和变更，再按旧布局顺序列出移除。
pub(super) fn changes(before: &[WheelSlot], after: &[WheelSlot]) -> Vec<Change> {
    let destinations: HashMap<_, _> = after
        .iter()
        .enumerate()
        .map(|(index, slot)| (cell(index, slot), index))
        .collect();
    let mut origins = vec![None; after.len()];
    let mut retained = Vec::new();
    let mut removed = Vec::new();
    for (index, slot) in before.iter().enumerate() {
        if let Some(&next) = destinations.get(&cell(index, slot)) {
            origins[next] = Some(index);
            retained.push(index);
        } else {
            removed.push(Change {
                before: Some(index),
                after: None,
            });
        }
    }

    // 数字键按槽位顺序选择。只比较共有格的相对次序，不把增删造成的整体平移算作换序。
    let mut previous_order = retained.into_iter();
    let mut result = Vec::new();
    for (next, origin) in origins.into_iter().enumerate() {
        if let Some(index) = origin {
            let same_order = previous_order.next() == Some(index);
            // 显式方位的分区数和半格偏移已包含在 WheelSlot 相等判断中。
            let same_division = before[index].position.is_some() || before.len() == after.len();
            if same_order && same_division && before[index] == after[next] {
                continue;
            }
        }
        result.push(Change {
            before: origin,
            after: Some(next),
        });
    }
    result.extend(removed);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings::ActionSpec, shortcut::ShortcutAction, wheels::WheelPosition};

    fn slot(sector: u8) -> WheelSlot {
        WheelSlot {
            label: "同名".into(),
            action: ActionSpec::SendShortcut(ShortcutAction::new(vec![0x41])),
            position: Some(WheelPosition {
                ring: 0,
                sector,
                sectors: 8,
                half_step: false,
            }),
            scene: None,
        }
    }

    fn pair(before: usize, after: usize) -> Change {
        Change {
            before: Some(before),
            after: Some(after),
        }
    }

    #[test]
    fn names_and_action_parameters_are_compared_in_their_own_scene() {
        let mut before = [slot(2), slot(2), slot(5)];
        before[1].scene = Some("work".into());
        let mut after = before.clone();
        assert!(changes(&before, &after).is_empty());
        let ActionSpec::SendShortcut(action) = &mut after[1].action else {
            panic!()
        };
        action.timing.key_down_delay_ms = 10;
        assert_eq!(changes(&before, &after), [pair(1, 1)]);
        after[2].label = "改名".into();
        assert_eq!(changes(&before, &after), [pair(1, 1), pair(2, 2)]);
        after[1].scene = Some("home".into());
        assert_eq!(
            changes(&before, &after),
            [
                Change {
                    before: None,
                    after: Some(1)
                },
                pair(2, 2),
                Change {
                    before: Some(1),
                    after: None
                },
            ]
        );
    }

    #[test]
    fn only_the_relative_order_of_retained_cells_counts_as_reordering() {
        let before = [slot(0), slot(1), slot(2), slot(3)];
        assert_eq!(
            changes(&before, &[slot(1), slot(0), slot(2), slot(3)]),
            [pair(1, 0), pair(0, 1)]
        );
        assert_eq!(
            changes(&before, &[slot(1), slot(2), slot(4), slot(3)]),
            [
                Change {
                    before: None,
                    after: Some(2)
                },
                Change {
                    before: Some(0),
                    after: None
                },
            ]
        );
    }

    #[test]
    fn matching_sector_numbers_in_different_rings_do_not_share_a_cell() {
        let inner = slot(0);
        let mut outer = inner.clone();
        outer.position.as_mut().unwrap().ring = 2;
        let added = Change {
            before: None,
            after: Some(0),
        };
        let removed = Change {
            before: Some(0),
            after: None,
        };
        assert_eq!(changes(&[], std::slice::from_ref(&outer)), [added]);
        assert_eq!(changes(&[inner], &[outer]), [added, removed]);
    }

    #[test]
    fn implicit_count_fixed_geometry_and_half_step_are_visible_changes() {
        let legacy = [slot(0), slot(1)].map(|mut slot| {
            slot.position = None;
            slot
        });
        assert!(changes(&legacy, &legacy).is_empty());
        assert_eq!(
            changes(&legacy, &legacy[..1]),
            [
                pair(0, 0),
                Change {
                    before: Some(1),
                    after: None
                },
            ]
        );
        let mut fixed = [slot(0), slot(1)];
        for slot in &mut fixed {
            slot.position.as_mut().unwrap().sectors = 2;
        }
        let both = [pair(0, 0), pair(1, 1)];
        assert_eq!(changes(&legacy, &fixed), both);
        assert_eq!(changes(&fixed, &[slot(0), slot(1)]), both);
        let mut offset = fixed.clone();
        for slot in &mut offset {
            slot.position.as_mut().unwrap().half_step = true;
        }
        assert_eq!(changes(&fixed, &offset), both);
    }
}
