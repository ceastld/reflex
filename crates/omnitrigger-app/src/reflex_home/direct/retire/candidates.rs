//! 只列出能按布局、原序号和方位明确核对的旧格，不在这里决定是否移除。
use super::super::legacy_id;
use super::{Cell, Kind};
use crate::{
    wheels::{WheelDefinition, WheelSlot},
    ActionSpec,
};
use std::collections::{HashMap, HashSet};

fn kind(label: &str) -> Option<Kind> {
    match label {
        "设置菜单" => Some(Kind::Settings),
        "网页收藏" => Some(Kind::Page),
        "云笔记" => Some(Kind::Note),
        "贴边隐藏" => Some(Kind::Hidden),
        _ => None,
    }
}

fn unique_position(slots: &[WheelSlot], index: usize) -> bool {
    let slot = &slots[index];
    let Some(position) = slot.position else {
        return false;
    };
    !slots.iter().enumerate().any(|(other, entry)| {
        other != index
            && (entry.label.trim() == slot.label.trim()
                || entry
                    .position
                    .is_some_and(|p| p.ring == position.ring && p.sector == position.sector))
    })
}

pub(super) fn replace_settings(slots: &mut [WheelSlot], index: usize) -> Result<(), String> {
    if !slots.get(index).is_some_and(|slot| {
        slot.scene.is_none() && slot.label == "设置菜单" && legacy_id(&slot.action).is_some()
    }) || !unique_position(slots, index)
    {
        return Err("原「设置菜单」格已变化，请返回重新核对。".into());
    }
    if slots.iter().any(|slot| {
        slot.label.trim() == "编辑轮盘" || matches!(slot.action, ActionSpec::EditWheel {})
    }) {
        return Err("已有「编辑轮盘」或同名格，请取消该布局的选择。".into());
    }
    slots[index].label = "编辑轮盘".into();
    slots[index].action = ActionSpec::EditWheel {};
    Ok(())
}

pub(super) fn scan(wheel: &WheelDefinition) -> Vec<Cell> {
    let mut origins = HashMap::new();
    let mut purposes = HashMap::new();
    let mut ambiguous = HashSet::new();
    let mut candidates = Vec::new();
    // 没有专属布局时，Chrome 使用通用格，仍要保留其中的网页收藏。
    let chrome_uses_common = wheel.override_for_process(Some("chrome.exe")).is_none();
    let layouts = std::iter::once((chrome_uses_common, &wheel.slots)).chain(
        wheel
            .app_overrides
            .iter()
            .map(|app| (app.process.eq_ignore_ascii_case("chrome.exe"), &app.slots)),
    );
    for (layout, (chrome, slots)) in layouts.enumerate() {
        for (index, slot) in slots.iter().enumerate() {
            let ActionSpec::External(external) = &slot.action else {
                continue;
            };
            // 同名外部调用须完全相同。其他布局已改为本地动作的同名格不参与对照。
            let label = slot.label.trim();
            if origins
                .insert(label, &slot.action)
                .is_some_and(|old| old != &slot.action)
            {
                ambiguous.insert(label);
            }
            // 停用项也可能和其他用途共用编号。仅在核对副本上移除停用原因。
            let id = match &external.disabled_reason {
                Some(reason) if reason.trim().is_empty() => None,
                Some(_) => {
                    let mut copy = external.clone();
                    copy.disabled_reason = None;
                    legacy_id(&ActionSpec::External(copy))
                }
                None => legacy_id(&slot.action),
            };
            let Some(id) = id else { continue };
            if let Some(previous) = purposes.insert(id, label) {
                if previous != label {
                    ambiguous.extend([previous, label]);
                }
            }
            let Some(kind) = kind(&slot.label) else {
                continue;
            };
            if slot.scene.is_some()
                || (chrome && kind == Kind::Page)
                || (kind == Kind::Hidden) != external.disabled_reason.is_some()
                || !unique_position(slots, index)
            {
                continue;
            }
            candidates.push((
                label,
                Cell {
                    layout,
                    index,
                    kind,
                },
            ));
        }
    }
    candidates
        .into_iter()
        .filter_map(|(label, cell)| (!ambiguous.contains(label)).then_some(cell))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        reflex_home::direct::tests::{menu, slot},
        wheels::{WheelPosition, Wheels},
    };
    use Kind::{Hidden, Note, Page, Settings};

    fn fixture(labels: &[&str]) -> WheelDefinition {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots = labels
            .iter()
            .enumerate()
            .map(|(index, &label)| {
                let mut external = menu();
                let id = uuid::Uuid::from_u128(index as u128 + 1);
                external.command.args[0] = format!("quicker:runaction:{id}");
                external.disabled_reason = (label == "贴边隐藏").then(|| "已停用".into());
                let mut cell = slot(label, ActionSpec::External(external));
                cell.position = Some(WheelPosition {
                    ring: 1,
                    sector: index as u8,
                    sectors: 8,
                    half_step: true,
                });
                cell
            })
            .collect();
        wheel.validate().unwrap();
        wheel
    }

    fn rows(wheel: &WheelDefinition) -> Vec<(usize, usize, Kind)> {
        scan(wheel)
            .into_iter()
            .map(|c| (c.layout, c.index, c.kind))
            .collect()
    }

    #[test]
    fn page_is_protected_where_chrome_uses_it_even_with_a_shared_call() {
        let mut wheel = fixture(&["网页收藏", "设置菜单"]);
        wheel.copy_layout_to_application(None, "other.exe").unwrap();
        assert_eq!(
            rows(&wheel),
            [(0, 1, Settings), (1, 0, Page), (1, 1, Settings)]
        );
        wheel
            .copy_layout_to_application(None, "CHROME.EXE")
            .unwrap();
        assert_eq!(
            rows(&wheel),
            [
                (0, 0, Page),
                (0, 1, Settings),
                (1, 0, Page),
                (1, 1, Settings),
                (2, 1, Settings),
            ]
        );
        wheel.app_overrides[1].slots[0].action = ActionSpec::Notification;
        assert_eq!(rows(&wheel)[0], (0, 0, Page));
    }

    #[test]
    fn ambiguous_labels_and_scene_overrides_block_only_their_own_layout() {
        let mut wheel = fixture(&["设置菜单", "云笔记", "贴边隐藏", "其他", "备注"]);
        wheel.copy_layout_to_application(None, "other.exe").unwrap();
        wheel.slots[3].scene = Some("work".into());
        wheel.slots[3].position = wheel.slots[0].position;
        wheel.slots[4].label = "云笔记".into();
        wheel.slots[4].action = ActionSpec::Notification;
        wheel.slots[2].scene = Some("work".into());
        assert_eq!(
            rows(&wheel),
            [(1, 0, Settings), (1, 1, Note), (1, 2, Hidden)]
        );
        let mut duplicate = wheel.app_overrides[0].slots[0].clone();
        duplicate.position.as_mut().unwrap().sector = 7;
        wheel.app_overrides[0].slots.push(duplicate);
        assert_eq!(rows(&wheel), [(1, 1, Note), (1, 2, Hidden)]);
        for cell in &mut wheel.app_overrides[0].slots {
            cell.position = None;
        }
        assert!(scan(&wheel).is_empty());
    }

    #[test]
    fn different_arguments_or_one_id_with_multiple_uses_veto_all_related_cells() {
        let mut wheel = fixture(&["设置菜单", "云笔记", "贴边隐藏"]);
        wheel.copy_layout_to_application(None, "other.exe").unwrap();
        let slots = &mut wheel.app_overrides[0].slots;
        let ActionSpec::External(call) = &mut slots[0].action else {
            panic!()
        };
        call.command.args.push("extra".into());
        slots[1].label = "自定义".into();
        assert_eq!(rows(&wheel), [(0, 2, Hidden), (1, 2, Hidden)]);
        wheel.app_overrides[0].slots[2].label = "其他用途".into();
        assert!(scan(&wheel).is_empty());
    }

    #[test]
    fn only_explicitly_disabled_hidden_actions_allow_a_reason_and_still_require_a_single_id() {
        let mut wheel = fixture(&["贴边隐藏", "云笔记"]);
        let before = wheel.clone();
        assert_eq!(rows(&wheel), [(0, 0, Hidden), (0, 1, Note)]);
        assert_eq!(wheel, before);
        for slot in &mut wheel.slots {
            let ActionSpec::External(call) = &mut slot.action else {
                panic!()
            };
            call.disabled_reason = (slot.label == "云笔记").then(|| "已停用".into());
        }
        assert!(scan(&wheel).is_empty());
        for reason in [" ", "已停用"] {
            let ActionSpec::External(hidden) = &mut wheel.slots[0].action else {
                panic!()
            };
            hidden.disabled_reason = Some(reason.into());
            if !reason.trim().is_empty() {
                hidden.command.args.push("extra".into());
            }
            assert!(scan(&wheel).is_empty());
        }
    }
}
