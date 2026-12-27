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
    let mut targets = HashMap::new();
    for &group in groups {
        let key = external_key(&group.action).ok_or(STALE)?;
        if &group.scope != scope || group.count == 0 || targets.insert(key, group).is_some() {
            return Err(STALE.into());
        }
    }
    // 其他组可能已完成替换。仅复核要省去的各组，不能只比较格子总数。
    let mut matched = 0;
    for current in scope.external_groups(wheel) {
        if let Some(&expected) = external_key(&current.action).and_then(|key| targets.get(&key)) {
            if expected != &current {
                return Err(STALE.into());
            }
            matched += 1;
        }
    }
    if matched != targets.len() {
        return Err(STALE.into());
    }

    let mut next = wheel.clone();
    let mut count = 0;
    let layouts = std::iter::once((None, &mut next.slots)).chain(
        next.app_overrides
            .iter_mut()
            .map(|app| (Some(app.process.as_str()), &mut app.slots)),
    );
    for (layout, slots) in layouts {
        let selected = |slot: &WheelSlot| {
            scope.includes(layout, slot)
                && external_key(&slot.action).is_some_and(|key| targets.contains_key(&key))
        };
        if !slots.iter().any(selected) {
            continue;
        }
        // 在原长度下固定均分轮盘的方向，只对有删减的布局操作。
        position_slots(slots);
        let removed: Vec<_> = slots.extract_if(.., |slot| selected(slot)).collect();
        if !slots.iter().any(|slot| slot.scene.is_none()) {
            return Err(format!(
                "“{}”布局至少要保留一个通用格，请保留或替换其中一项。",
                layout.unwrap_or("通用")
            ));
        }
        check_fallbacks(slots, &removed, scenes)?;
        count += removed.len();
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
}
