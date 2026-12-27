use super::*;
use crate::{
    wheel_scenes::{resolve_for_target, TargetContext},
    wheels::{WheelAccent, WheelActionRef, WheelPosition},
};
use omnitrigger_core::WindowRole;

const SOURCE: &str = "source";
const TARGET: &str = "target";
const PROCESS: &str = "Chrome.EXE";

fn slot(label: &str, sector: u8, scene: Option<&str>) -> WheelSlot {
    WheelSlot {
        label: label.into(),
        action: ActionSpec::Notification,
        position: Some(WheelPosition {
            ring: 1,
            sector,
            sectors: 16,
            half_step: true,
        }),
        scene: scene.map(str::to_owned),
    }
}

fn wheels() -> Wheels {
    let mut source = Wheels::default().wheels.remove(0);
    let mut target = source.clone();
    source.id = SOURCE.into();
    source.name = "筛选副本".into();
    source.accent = WheelAccent::Amber;
    source.slots[0].label = "副本通用".into();
    source.copy_layout_to_application(None, PROCESS).unwrap();
    source.app_overrides[0].slots = vec![
        slot("工作场景", 9, Some("work")),
        slot("第二格", 1, None),
        slot("被覆盖", 9, None),
        slot("未命中场景", 2, Some("other")),
    ];
    source.app_overrides[0].slots[0].action = ActionSpec::ShowSearch;
    target.id = TARGET.into();
    target.name = "原轮盘".into();
    target.accent = WheelAccent::Violet;
    for name in ["chrome", "code.exe", "chrome.exe"] {
        target.copy_layout_to_application(None, name).unwrap();
    }
    target.app_overrides[2].slots = vec![slot("原格", 0, None), slot("原场景", 0, Some("old"))];
    Wheels {
        wheels: vec![target, source],
    }
}

fn scenes(work: &str, old: &str) -> CompiledScenes {
    crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "work": {"process_scope": {"allow": [work]}},
            "other": {"process_scope": {"allow": ["code"]}},
            "old": {"process_scope": {"allow": [old]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap()
}

fn draft(wheels: &Wheels) -> LayoutCopy {
    let source = &wheels.wheels[1];
    LayoutCopy {
        source: Layout::capture(source, &source.app_overrides[0]),
        review: None,
    }
}

fn bindings() -> [Binding; 1] {
    let mut binding = crate::settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = ProcessScope::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: TARGET.into(),
    });
    [binding]
}

#[test]
fn targets_require_a_different_wheel_and_different_slots_for_the_exact_image() {
    let mut wheels = wheels();
    let mut same = wheels.wheels[1].clone();
    same.id = "same".into();
    same.app_overrides[0].process = "CHROME.exe".into();
    let mut legacy = wheels.wheels[0].clone();
    legacy.id = "legacy".into();
    legacy.app_overrides.truncate(2);
    wheels.wheels.extend([same, legacy]);
    let mut copy = draft(&wheels);
    let candidates: Vec<_> = targets(&wheels, SOURCE, &copy.source.app)
        .map(|(wheel, app)| (wheel.id.as_str(), app.process.as_str()))
        .collect();
    assert_eq!(candidates, [(TARGET, "chrome.exe")]);
    // 即使选择期间来源有变化、已不同于快照，也不能作为自己的目标。
    wheels.wheels[1].app_overrides[0].slots[0].label = "已编辑".into();
    let scenes = scenes("chrome", "chrome");
    for id in [SOURCE, "same", "legacy", "missing"] {
        assert!(copy.choose(&wheels, id, &[], &scenes).is_err());
        assert!(copy.review.is_none());
    }
}

#[test]
fn original_binding_resolves_the_new_app_slots_without_touching_other_layouts() {
    let wheels = wheels();
    let bindings = bindings();
    let scenes = scenes("chrome", "chrome");
    let mut copy = draft(&wheels);
    copy.choose(&wheels, TARGET, &bindings, &scenes).unwrap();
    let proposed = copy
        .build(&wheels, SOURCE, PROCESS, &bindings, &scenes)
        .unwrap();
    let mut expected = wheels.clone();
    expected.wheels[0].app_overrides[2]
        .slots
        .clone_from(&wheels.wheels[1].app_overrides[0].slots);
    assert_eq!(proposed, expected);

    let binding = application_binding(&bindings, TARGET, "chrome.exe").unwrap();
    let ActionSpec::ShowWheel(reference) = &binding.action else {
        panic!()
    };
    let target = proposed
        .wheels
        .iter()
        .find(|w| w.id == reference.wheel_id)
        .unwrap();
    let resolve = |wheel: &WheelDefinition, process: &str| {
        resolve_for_target(
            wheel,
            &scenes,
            Some(process),
            TargetContext {
                process: Some(process),
                role: WindowRole::Application,
            },
        )
    };
    let (visible, keys) = resolve(target, "CHROME.EXE");
    assert_eq!(visible.slots.len(), 2);
    assert_eq!(visible.slots[0].action, ActionSpec::ShowSearch);
    assert_eq!(visible.slots[1].label, "第二格");
    assert_eq!(
        keys,
        [0, 1].map(|i| WheelSlotKey::new(target, Some("chrome.exe"), i))
    );
    for process in ["chrome", "code.exe", "reader.exe"] {
        assert_eq!(
            resolve(target, process),
            resolve(&wheels.wheels[0], process)
        );
    }
}

#[test]
fn review_rechecks_both_layouts_binding_and_scenes_even_if_the_old_scene_disappears() {
    let wheels = wheels();
    let original = bindings();
    let definitions = scenes("chrome", "chrome");
    let mut copy = draft(&wheels);
    copy.choose(&wheels, TARGET, &original, &definitions)
        .unwrap();
    let build = |current: &Wheels, bindings: &[Binding], scenes: &CompiledScenes| {
        copy.build(current, SOURCE, PROCESS, bindings, scenes)
    };
    assert!(build(&wheels, &original, &definitions).is_ok());
    for (index, app) in [(0, 2), (1, 0)] {
        let mut changed = wheels.clone();
        changed.wheels[index].app_overrides[app].slots[0].label = "已编辑".into();
        assert!(build(&changed, &original, &definitions).is_err());
    }
    let mut changed = original.clone();
    changed[0].enabled = false;
    assert!(build(&wheels, &changed, &definitions).is_err());
    assert!(copy
        .build(&wheels, TARGET, PROCESS, &original, &definitions)
        .is_err());
    assert!(copy
        .build(&wheels, SOURCE, "chrome", &original, &definitions)
        .is_err());
    for modified in [scenes("editor", "chrome"), scenes("chrome", "editor")] {
        assert!(build(&wheels, &original, &modified).is_err());
    }
}

#[test]
fn only_the_last_page_can_apply_a_legacy_layout_and_it_stays_implicit() {
    let mut wheels = wheels();
    let legacy = wheels.wheels[1].slots.clone();
    wheels.wheels[1].app_overrides[0].slots.clone_from(&legacy);
    wheels.wheels[0].app_overrides[2].slots = (0..=PAGE_SIZE)
        .map(|i| slot("原格", i as u8, None))
        .collect();
    let scenes = CompiledScenes::default();
    let mut copy = draft(&wheels);
    assert!(copy.build(&wheels, SOURCE, PROCESS, &[], &scenes).is_err());
    copy.choose(&wheels, TARGET, &[], &scenes).unwrap();
    let review = copy.review.as_ref().unwrap();
    assert_eq!((review.page, review.pages()), (0, 2));
    assert!(copy.build(&wheels, SOURCE, PROCESS, &[], &scenes).is_err());
    copy.review.as_mut().unwrap().page = 1;
    let proposed = copy.build(&wheels, SOURCE, PROCESS, &[], &scenes).unwrap();
    assert_eq!(proposed.wheels[0].app_overrides[2].slots, legacy);
}
