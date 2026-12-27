use super::*;
use crate::wheel_workspace::position_slots;
use omnitrigger_core::ProcessScope;

pub(super) fn omit(
    wheel: &mut WheelDefinition,
    scope: &ReplacementScope,
    groups: &[&ExternalGroup],
    scenes: &CompiledScenes,
) -> Result<usize, String> {
    if groups.is_empty() {
        return Ok(0);
    }
    const STALE: &str = "要省去的外部动作、格子数或范围已变化，请重新筛选。";
    let mut targets = HashSet::new();
    let mut whole = HashMap::new();
    for &group in groups {
        let key = external_key(&group.action).ok_or(STALE)?;
        if !group.matches_source(wheel, scope)
            || group.cells.is_empty()
            || group.count != group.cells.len()
            || (group.individual && group.count != 1)
            || (!group.individual && whole.insert(key, group).is_some())
            || group.cells.iter().any(|&cell| !targets.insert(cell))
        {
            return Err(STALE.into());
        }
    }
    // 仅整组决定要求未漏选范围内的同一命令。拆开的其他格可能已替换或要求保留。
    if !whole.is_empty() {
        let mut matched = 0;
        for current in scope.external_groups(wheel) {
            if let Some(&expected) = external_key(&current.action).and_then(|key| whole.get(&key)) {
                if expected != &current {
                    return Err(STALE.into());
                }
                matched += 1;
            }
        }
        if matched != whole.len() {
            return Err(STALE.into());
        }
    }

    let mut next = wheel.clone();
    let mut count = 0;
    let layouts = std::iter::once((None, &mut next.slots)).chain(
        next.app_overrides
            .iter_mut()
            .map(|app| (Some(app.process.as_str()), &mut app.slots)),
    );
    for (layout, (name, slots)) in layouts.enumerate() {
        if !(0..slots.len()).any(|slot| targets.contains(&Cell { layout, slot })) {
            continue;
        }
        // 在原长度下固定均分轮盘的方向，只对有删减的布局操作。
        position_slots(slots);
        let mut cell = Cell { layout, slot: 0 };
        let removed: Vec<_> = slots
            .extract_if(.., |_| {
                let selected = targets.remove(&cell);
                cell.slot += 1;
                selected
            })
            .collect();
        if !slots.iter().any(|slot| slot.scene.is_none()) {
            return Err(format!(
                "“{}”布局至少要保留一个通用格，请保留或替换其中一项。",
                name.unwrap_or("通用")
            ));
        }
        check_fallbacks(slots, &removed, scenes)?;
        count += removed.len();
    }
    if !targets.is_empty() {
        return Err(STALE.into());
    }
    next.validate()?;
    *wheel = next;
    Ok(count)
}

fn check_fallbacks(
    retained: &[WheelSlot],
    removed: &[WheelSlot],
    scenes: &CompiledScenes,
) -> Result<(), String> {
    if !removed.iter().any(|slot| slot.scene.is_some()) {
        return Ok(());
    }
    // 运行时只有白名单会盖过低优先级格（通用或仅黑名单）。
    // 同方位的低优先级格最多一个，只查整批省去后仍会留下的格子。
    let mut lower = HashMap::new();
    for slot in retained {
        let scope = match &slot.scene {
            Some(name) => crate::wheel_scenes::scene_scope(scenes, name)?,
            None => ProcessScope::default(),
        };
        if scope.specificity() == 0 {
            let pos = slot.position.ok_or("保留的格子缺少方位。")?;
            if lower.insert((pos.ring, pos.sector), scope).is_some() {
                return Err("同方位的低优先级格子存在冲突，请先调整场景。".into());
            }
        }
    }
    for slot in removed {
        let Some(scene) = &slot.scene else { continue };
        let scope = crate::wheel_scenes::scene_scope(scenes, scene)?;
        let pos = slot.position.ok_or("省去的场景格缺少方位。")?;
        if scope.specificity() > 0
            && lower
                .get(&(pos.ring, pos.sector))
                .is_some_and(|other| scope.intersects(other))
        {
            return Err(format!(
                "省去场景“{scene}”的“{}”会露出同方位的其他动作，请更换范围一并省去，或保留此项。",
                slot.label
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheel_workspace::replacements::tests::external;

    #[test]
    fn only_the_selected_call_and_layout_change_without_redistributing_sectors() {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots[0].action = external("one", None);
        wheel.slots[1].action = external("two", None);
        wheel.slots[2].action = external("one", Some("已停用"));
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        let before = wheel.clone();
        let scope = ReplacementScope::Current(Some(WheelScope::App("chrome.exe".into())));
        let groups = scope.external_groups(&wheel);
        let scenes = CompiledScenes::default();
        assert_eq!(omit(&mut wheel, &scope, &[], &scenes), Ok(0));
        assert_eq!(wheel, before);
        assert_eq!(omit(&mut wheel, &scope, &[&groups[0]], &scenes), Ok(1));
        assert_eq!(wheel.slots, before.slots);
        let slots = &wheel.app_overrides[0].slots;
        assert_eq!(slots.len(), 3);
        for (i, slot) in slots.iter().enumerate() {
            let pos = slot.position.unwrap();
            assert_eq!((pos.sector as usize, pos.sectors), (i + 1, 4));
            assert_eq!(slot.action, before.slots[i + 1].action);
        }
    }

    #[test]
    fn stale_or_duplicate_groups_cannot_silently_omit_a_subset() {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots[0].action = external("a", None);
        wheel.slots[1].action = external("b", None);
        wheel.slots[2].action = external("b", None);
        let scope = ReplacementScope::All;
        let groups = scope.external_groups(&wheel);
        let scenes = CompiledScenes::default();
        let before = wheel.clone();
        let a = &groups[0];
        assert!(omit(&mut wheel, &scope, &[a, a], &scenes).is_err());
        assert!(omit(&mut wheel, &ReplacementScope::Current(None), &[a], &scenes).is_err());
        assert_eq!(wheel, before);
        // 两组命令仍然存在，总格数也未变，但各自的格数变了。
        wheel.slots[2].action = a.action.clone();
        let changed = wheel.clone();
        assert!(omit(&mut wheel, &scope, &[a, &groups[1]], &scenes).is_err());
        assert_eq!(wheel, changed);
        wheel.slots[1].action = external("gone", None);
        let changed = wheel.clone();
        assert!(omit(&mut wheel, &scope, &[&groups[1]], &scenes).is_err());
        assert_eq!(wheel, changed);
    }

    #[test]
    fn emptying_a_later_layout_rolls_back_earlier_omissions() {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots[0].action = external("one", None);
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        wheel.app_overrides[0].slots.truncate(1);
        let before = wheel.clone();
        let scope = ReplacementScope::All;
        let groups = scope.external_groups(&wheel);
        let error = omit(
            &mut wheel,
            &scope,
            &[&groups[0]],
            &CompiledScenes::default(),
        )
        .unwrap_err();
        assert!(error.contains("通用格"));
        assert_eq!(wheel, before);
    }

    fn layered() -> (WheelDefinition, CompiledScenes) {
        let mut wheel = Wheels::default().wheels.remove(0);
        position_slots(&mut wheel.slots);
        wheel.slots[0].action = external("base", None);
        wheel.slots.push(WheelSlot {
            scene: Some("browser".into()),
            action: external("top", None),
            ..wheel.slots[0].clone()
        });
        let definitions = serde_json::json!({
            "browser": {"process_scope": {"allow": ["chrome"]}},
            "not-editor": {"process_scope": {"deny": ["code"]}},
            "not-browser": {"process_scope": {"deny": ["chrome"]}}
        });
        let scenes = crate::scenes::compile(
            &serde_json::from_value(definitions).unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap();
        (wheel, scenes)
    }

    #[test]
    fn scene_only_cannot_reveal_a_shared_action_but_omitting_both_is_safe() {
        let (mut wheel, scenes) = layered();
        let scope = ReplacementScope::Current(Some(WheelScope::Scene("browser".into())));
        let top = scope.external_groups(&wheel).remove(0);
        let before = wheel.clone();
        let error = omit(&mut wheel, &scope, &[&top], &scenes).unwrap_err();
        assert!(error.contains("同方位"));
        assert_eq!(wheel, before);

        let all = ReplacementScope::All;
        let groups = all.external_groups(&wheel);
        assert_eq!(
            omit(&mut wheel, &all, &[&groups[0], &groups[1]], &scenes),
            Ok(2)
        );
        assert_eq!(wheel.slots, before.slots[1..4]);
    }

    #[test]
    fn lower_priority_scene_only_blocks_if_it_intersects() {
        let (mut wheel, scenes) = layered();
        let scope = ReplacementScope::Current(Some(WheelScope::Scene("browser".into())));
        let top = scope.external_groups(&wheel).remove(0);
        wheel.slots[0].scene = Some("not-editor".into());
        let before = wheel.clone();
        assert!(omit(&mut wheel, &scope, &[&top], &scenes).is_err());
        assert_eq!(wheel, before);
        wheel.slots[0].scene = Some("not-browser".into());
        assert_eq!(omit(&mut wheel, &scope, &[&top], &scenes), Ok(1));
        assert_eq!(wheel.slots[0].scene.as_deref(), Some("not-browser"));
    }

    #[test]
    fn individual_omission_keeps_other_cells_with_the_same_call_and_prior_replacements() {
        let mut wheel = Wheels::default().wheels.remove(0);
        for slot in &mut wheel.slots[..3] {
            slot.action = external("same", None);
        }
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        let scope = ReplacementScope::All;
        let group = scope.external_groups(&wheel).remove(0);
        let one = group.for_cell(&wheel, Cell { layout: 1, slot: 1 }).unwrap();
        wheel.app_overrides[0].slots[0].action = ActionSpec::Notification;
        let before = wheel.clone();
        assert_eq!(
            omit(&mut wheel, &scope, &[&one], &CompiledScenes::default()),
            Ok(1)
        );
        assert_eq!(wheel.slots, before.slots);
        let slots = &wheel.app_overrides[0].slots;
        assert_eq!(slots.len(), 3);
        assert_eq!(slots[0].action, ActionSpec::Notification);
        assert_eq!(slots[1].action, group.action);
        assert_eq!(slots[1].position.unwrap().sector, 2);
    }

    #[test]
    fn same_position_and_command_still_distinguish_scene_cells() {
        let (mut wheel, scenes) = layered();
        wheel.slots[0].scene = Some("not-browser".into());
        wheel.slots[0].action = wheel.slots[4].action.clone();
        let scope = ReplacementScope::All;
        let group = scope.external_groups(&wheel).remove(0);
        let top = group.for_cell(&wheel, Cell { layout: 0, slot: 4 }).unwrap();
        let before = wheel.clone();
        assert_eq!(omit(&mut wheel, &scope, &[&top], &scenes), Ok(1));
        assert_eq!(wheel.slots, before.slots[..4]);
    }

    #[test]
    fn overlapping_stale_and_incomplete_decisions_are_rejected_atomically() {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots[0].action = external("same", None);
        wheel.slots[1].action = external("same", None);
        let scope = ReplacementScope::All;
        let group = scope.external_groups(&wheel).remove(0);
        let first = group.for_cell(&wheel, group.cells[0]).unwrap();
        let scenes = CompiledScenes::default();
        let before = wheel.clone();
        assert!(omit(&mut wheel, &scope, &[&first, &first], &scenes).is_err());
        assert!(omit(&mut wheel, &scope, &[&group, &first], &scenes).is_err());
        let mut partial = first.clone();
        partial.individual = false;
        assert!(omit(&mut wheel, &scope, &[&partial], &scenes).is_err());
        let mut malformed = group.clone();
        malformed.individual = true;
        assert!(omit(&mut wheel, &scope, &[&malformed], &scenes).is_err());
        malformed = group.clone();
        malformed.cells.swap(0, 1);
        assert!(omit(&mut wheel, &scope, &[&malformed], &scenes).is_err());
        assert_eq!(wheel, before);
        wheel.slots[0].action = ActionSpec::Notification;
        let changed = wheel.clone();
        assert!(omit(&mut wheel, &scope, &[&first], &scenes).is_err());
        assert_eq!(wheel, changed);
    }

    #[test]
    fn mixed_individual_and_whole_decisions_use_original_indices_in_any_order() {
        let mut wheel = Wheels::default().wheels.remove(0);
        for slot in &mut wheel.slots[..3] {
            slot.action = external("split", None);
        }
        wheel.slots[3].action = external("whole", None);
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        let scope = ReplacementScope::All;
        let groups = scope.external_groups(&wheel);
        let first = groups[0]
            .for_cell(&wheel, Cell { layout: 0, slot: 0 })
            .unwrap();
        let third = groups[0]
            .for_cell(&wheel, Cell { layout: 0, slot: 2 })
            .unwrap();
        let decisions = [&third, &groups[1], &first];
        assert_eq!(
            omit(&mut wheel, &scope, &decisions, &CompiledScenes::default()),
            Ok(4)
        );
        assert_eq!(wheel.slots.len(), 1);
        let position = wheel.slots[0].position.unwrap();
        assert_eq!((position.sector, position.sectors), (1, 4));
        let app = &wheel.app_overrides[0].slots;
        assert_eq!(app.len(), 3);
        assert!(app.iter().all(|slot| slot.action == groups[0].action));
    }
}
