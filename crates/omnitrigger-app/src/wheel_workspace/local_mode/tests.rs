use super::*;
use crate::{
    eaclip::Verb,
    execution::CommandAction,
    external_action::ExternalAction,
    plugins::Plugins,
    radial_wheel::{drag_slot_for_definition, hit_slot_for_definition, wheel_size},
    service::{SettingsFile, TriggerService},
};

fn fixture() -> (WheelDefinition, [Binding; 1]) {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = ["文件菜单", "打开网页", "设置菜单", "旧入口"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| WheelSlot {
            label: label.into(),
            scene: None,
            position: None,
            action: ActionSpec::External(ExternalAction {
                provider: "Quicker".into(),
                disabled_reason: (i == 3).then(|| "已停用".into()),
                command: CommandAction {
                    program: if cfg!(windows) {
                        r"C:\Synthetic\QuickerStarter.exe"
                    } else {
                        "/synthetic/QuickerStarter.exe"
                    }
                    .into(),
                    args: vec![format!(
                        "quicker:runaction:{}",
                        uuid::Uuid::from_u128(i as u128 + 1)
                    )],
                    working_directory: None,
                },
            }),
        })
        .collect();
    position_slots(&mut wheel.slots);
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    wheel.validate().unwrap();
    let mut binding = crate::settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    (wheel, [binding])
}

fn open(
    wheel: &WheelDefinition,
    scenes: &CompiledScenes,
    ids: &mut HashMap<WheelSlotKey, u64>,
) -> ActiveWheel {
    let process = Some("chrome.exe");
    ActiveWheel::for_target(
        wheel,
        scenes,
        process,
        TargetContext {
            process,
            role: WindowRole::Application,
        },
        ids,
        &mut TriggerService::new(Vec::new(), SettingsFile),
    )
    .unwrap()
}

#[test]
fn projection_keeps_runtime_ids_and_blocks_the_same_click_and_prepaint_drag() {
    let (saved, bindings) = fixture();
    let before = saved.clone();
    let mut ids = HashMap::new();
    let mut active = open(&saved, &CompiledScenes::default(), &mut ids);
    let original = active.clone();
    let map = wheel_local_actions(&saved, &bindings, &ExcludedApplications::default());
    active.project_local(&saved, &ids, map, BLOCKED);
    assert_eq!(active.runtime_ids, original.runtime_ids);
    let (id, _, menu) = active.selection(0).unwrap();
    let key = WheelSlotKey::new(&saved, Some("chrome.exe"), 0);
    let old = &saved.app_overrides[0].slots[0];
    assert_eq!(id, ids[&key]);
    assert_eq!(active.local_source(id), Some(&(key, old.clone())));
    assert_eq!(menu.position, old.position);
    let ActionSpec::Plugin(reference) = &menu.action else {
        panic!()
    };
    assert_eq!(Verb::from_reference(reference), Some(Verb::FileMenu));
    let mut plugins = Plugins::default();
    plugins.simulate_eaclip_install(Err("不可用".into()));
    assert!(plugins.availability(reference).is_err());
    assert_eq!(active.selection(0).unwrap().2, menu);
    assert!(matches!(
        active.selection(2).unwrap().2.action,
        ActionSpec::EditWheel {}
    ));
    let definition = &active.definition;
    let center = wheel_size(definition) / 2.;
    let click = hit_slot_for_definition((center + 120., center), definition).unwrap();
    let drag = drag_slot_for_definition((0, 0), (120, 0), definition, 8, 1.).unwrap();
    assert_eq!((click, drag), (1, 1));
    assert_eq!(active.target_error(&definition.slots[click]), Some(BLOCKED));
    assert_eq!(active.selection(drag), Err(BLOCKED));
    assert_eq!(active.selection(3), Err(BLOCKED));
    assert_eq!(original.selection(0).unwrap().2, *old);
    assert_eq!(saved, before);
}

#[test]
fn even_layouts_keep_the_same_click_and_drag_targets_when_quicker_is_disabled() {
    let (mut saved, bindings) = fixture();
    for slots in [&mut saved.slots, &mut saved.app_overrides[0].slots] {
        slots[1].label = "剪贴板".into();
        slots[2].label = "未知动作".into();
        for slot in slots {
            slot.position = None;
        }
    }
    saved.validate().unwrap();
    let before = saved.clone();
    let excluded = ExcludedApplications::default();
    let mut ids = HashMap::new();
    let mut triggers = TriggerService::new(bindings.to_vec(), SettingsFile);
    for (process, layout) in [("notepad.exe", None), ("chrome.exe", Some("chrome.exe"))] {
        let original = ActiveWheel::for_target(
            &saved,
            &CompiledScenes::default(),
            Some(process),
            TargetContext {
                process: Some(process),
                role: WindowRole::Application,
            },
            &mut ids,
            &mut triggers,
        )
        .unwrap();
        let mut active = original.clone();
        let map = wheel_local_actions(&saved, &bindings, &excluded);
        active.project_local(&saved, &ids, map, BLOCKED);
        assert_eq!(active.runtime_ids, original.runtime_ids);
        let mut expected = original.definition.clone();
        for (index, verb, delta) in [
            (0, Verb::FileMenu, (0, -120)),
            (1, Verb::ClipToggle, (120, 0)),
        ] {
            let key = WheelSlotKey::new(&saved, layout, index);
            let id = ids[&key];
            let old = expected.slots[index].clone();
            assert_eq!(old.position, None);
            expected.slots[index].action =
                ActionSpec::Plugin(crate::plugins::PluginActionRef::eaclip(verb));
            for (wheel, slot) in [(&original, &old), (&active, &expected.slots[index])] {
                let def = &wheel.definition;
                let center = wheel_size(def) / 2.;
                let point = (center + delta.0 as f32, center + delta.1 as f32);
                let click = hit_slot_for_definition(point, def).unwrap();
                let drag = drag_slot_for_definition((0, 0), delta, def, 8, 1.).unwrap();
                assert_eq!((click, drag), (index, index));
                assert_eq!(
                    wheel.selection(click).unwrap(),
                    (id, saved.name.clone(), slot.clone())
                );
            }
            assert_eq!(active.local_source(id), Some(&(key, old)));
        }
        assert_eq!(active.definition, expected);
        assert_eq!(active.selection(2), Err(BLOCKED));
    }
    assert_eq!(saved, before);
    let wheels = Wheels {
        wheels: vec![saved],
    };
    let summary = Summary::new(true, &wheels, &bindings, &excluded);
    assert_eq!(
        summary.replacements,
        BTreeMap::from([("文件菜单", 2), ("剪贴板历史", 2)])
    );
    assert_eq!((summary.blocked, summary.already_disabled), (2, 2));
}

#[test]
fn scene_at_the_same_position_cannot_borrow_the_ordinary_runtime_key() {
    let (mut saved, bindings) = fixture();
    let none = ExcludedApplications::default();
    let previous = wheel_local_actions(&saved, &bindings, &none);
    let key = WheelSlotKey::new(&saved, Some("chrome.exe"), 0);
    assert!(previous.contains_key(&key));
    let mut ids = HashMap::from([(key.clone(), 99)]);
    let slots = &mut saved.app_overrides[0].slots;
    slots.push(WheelSlot {
        scene: Some("web".into()),
        ..slots[0].clone()
    });
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({"web":{"process_scope":{"allow":["chrome"]}}}))
            .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    crate::wheel_scenes::check_wheel(&saved, &scenes).unwrap();
    assert!(!wheel_local_actions(&saved, &bindings, &none).contains_key(&key));
    let mut active = open(&saved, &scenes, &mut ids);
    active.project_local(&saved, &ids, previous, BLOCKED);
    // 场景覆盖了上方格。显示顺序改变，原格与场景的标签、位置、动作仍完全相同。
    let index = drag_slot_for_definition((0, 0), (0, -120), &active.definition, 8, 1.).unwrap();
    assert_eq!(active.definition.slots[index], saved.slots[0]);
    assert_eq!(
        active.runtime_ids[index],
        ids[&WheelSlotKey::new(&saved, Some("chrome.exe"), 4)]
    );
    assert!(active.local_source(active.runtime_ids[index]).is_none());
    assert_eq!(active.selection(index), Err(BLOCKED));
}

#[test]
fn summary_counts_projected_blocked_and_already_disabled_slots_separately() {
    let (wheel, bindings) = fixture();
    let wheels = Wheels {
        wheels: vec![wheel],
    };
    let summary = Summary::new(true, &wheels, &bindings, &ExcludedApplications::default());
    assert_eq!(
        summary.replacements,
        BTreeMap::from([("文件菜单", 2), ("编辑轮盘", 2)])
    );
    assert_eq!((summary.blocked, summary.already_disabled), (2, 2));
    let excluded = ExcludedApplications::new(vec!["CHROME.EXE".into()]).unwrap();
    let scoped = Summary::new(true, &wheels, &bindings, &excluded);
    assert_eq!(
        scoped.replacements,
        BTreeMap::from([("文件菜单", 1), ("编辑轮盘", 1)])
    );
    assert_eq!((scoped.blocked, scoped.already_disabled), (4, 2));
}
