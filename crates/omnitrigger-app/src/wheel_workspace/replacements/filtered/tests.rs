use super::super::tests::external;
use super::*;
use crate::wheels::{WheelActionRef, WheelPosition};

fn fixture() -> (Wheels, Vec<Binding>) {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    let slot = |name: &str, action| WheelSlot {
        label: name.into(),
        action,
        position: None,
        scene: None,
    };
    wheel.slots = vec![
        slot("自定义查询", external("lookup", None)),
        slot("查询别名", external("lookup", None)),
        slot("网页收藏", external("collect", None)),
        slot("原样保留", external("lookup", Some("未安装"))),
        slot("本地提示", ActionSpec::Notification),
    ];
    for process in ["chrome.exe", "code.exe"] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    let mut binding = crate::settings::defaults().remove(0);
    binding.message = "自定义查询".into();
    binding.action = ActionSpec::ShowSearch;
    (wheels, vec![binding])
}

fn chrome() -> ReplacementScope {
    ReplacementScope::Current(Some(WheelScope::App("chrome.exe".into())))
}

fn build(draft: &Draft, wheels: &Wheels, bindings: &[Binding]) -> Result<WheelDefinition, String> {
    draft.build(
        wheels,
        0,
        &draft.scope,
        bindings,
        &CompiledScenes::default(),
        |_| None,
    )
}

#[test]
fn selection_defaults_to_keep_and_bulk_toggles_preserve_replacements() {
    let (wheels, bindings) = fixture();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    assert!(matches!(draft.step, Step::Select));
    assert_eq!(draft.rows.len(), 3);
    assert!(draft.rows.iter().all(|row| matches!(row.pick, Pick::Keep)));
    assert_eq!(
        draft.counts(),
        Counts {
            kept: 4,
            outside: 8,
            ..Counts::default()
        }
    );
    assert_eq!(draft.counts().remaining(), 12);
    assert!(build(&draft, &wheels, &bindings).is_err());

    draft.set_omitted(Some(0), true);
    draft.open_choices(0, &catalog).unwrap();
    draft.set_omitted(None, false);
    draft.choose(usize::MAX);
    assert!(matches!(draft.step, Step::Candidates { index: 0, .. }));
    // 从候选页返回不会改变此前的省去选择。
    draft.step = Step::Select;
    assert!(matches!(draft.rows[0].pick, Pick::Omit));
    draft.open_choices(0, &catalog).unwrap();
    draft.choose(0);
    assert!(matches!(draft.step, Step::Select));
    draft.set_omitted(None, true);
    assert_eq!(
        draft.counts(),
        Counts {
            kept: 0,
            omitted: 2,
            replaced: 2,
            outside: 8
        }
    );
    assert_eq!(draft.counts().remaining(), 8);
    draft.set_omitted(None, false);
    assert_eq!(
        draft.counts(),
        Counts {
            kept: 2,
            omitted: 0,
            replaced: 2,
            outside: 8
        }
    );
    draft.set_omitted(Some(0), false);
    assert_eq!(draft.counts().changed(), 0);
}

#[test]
fn copy_preserves_other_layouts_and_uses_the_original_sector_numbers() {
    let (wheels, bindings) = fixture();
    let original = wheels.clone();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft
        .open_choices(0, &Catalog::new(&wheels, &bindings))
        .unwrap();
    draft.choose(0);
    draft.set_omitted(Some(1), true);
    let preview = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(draft.counts().remaining(), 9);
    draft.step = Step::Review;
    draft.set_omitted(None, false);
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), preview);

    let mut expected = original.wheels[0].clone();
    expected.id.clone_from(&draft.id);
    expected.name.clone_from(&draft.name);
    let slots = &mut expected.app_overrides[0].slots;
    slots[0].action = ActionSpec::ShowSearch;
    slots[1].action = ActionSpec::ShowSearch;
    slots.remove(2);
    for (slot, sector) in slots.iter_mut().zip([0, 1, 3, 4]) {
        slot.position = Some(WheelPosition {
            ring: 0,
            sector,
            sectors: 5,
            half_step: false,
        });
    }
    assert_eq!(preview, expected);
    assert_ne!(preview.id, original.wheels[0].id);
    assert_eq!(wheels, original);
    assert_eq!(draft.source, original.wheels[0]);
}

#[test]
fn review_rechecks_scope_source_binding_and_dependency_before_copying() {
    let (wheels, bindings) = fixture();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft
        .open_choices(0, &Catalog::new(&wheels, &bindings))
        .unwrap();
    draft.choose(0);
    draft.set_omitted(Some(1), true);
    let preview = build(&draft, &wheels, &bindings).unwrap();
    draft.step = Step::Review;
    let scenes = CompiledScenes::default();
    assert!(draft
        .build(
            &wheels,
            0,
            &ReplacementScope::All,
            &bindings,
            &scenes,
            |_| None
        )
        .is_err());
    let mut modified = wheels.clone();
    modified.wheels[0].app_overrides[1].slots[0].label = "范围外也已修改".into();
    assert!(build(&draft, &modified, &bindings).is_err());
    let mut other = bindings.clone();
    other[0].spec.id += 1;
    assert!(build(&draft, &wheels, &other).is_err());
    assert!(build(&draft, &wheels, &[]).is_err());
    let error = draft
        .build(&wheels, 0, &chrome(), &bindings, &scenes, |action| {
            assert_eq!(action, &ActionSpec::ShowSearch);
            Some("依赖不可用".into())
        })
        .unwrap_err();
    assert!(error.contains("依赖不可用"));
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), preview);
}

#[test]
fn omission_only_copy_refuses_an_id_reserved_after_review() {
    let (wheels, _) = fixture();
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &[]).unwrap();
    draft.set_omitted(None, true);
    assert_eq!(draft.counts().remaining(), 0);
    let preview = build(&draft, &wheels, &[]).unwrap();
    assert!(layouts(&preview)
        .all(|(_, slots)| slots.len() == 1 && slots[0].action == ActionSpec::Notification));
    draft.step = Step::Review;
    let mut binding = crate::settings::defaults().remove(0);
    binding.enabled = false;
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: preview.id.clone(),
    });
    assert!(build(&draft, &wheels, &[binding]).is_err());
    let mut occupied = wheels.clone();
    occupied.wheels.push(preview);
    assert!(build(&draft, &occupied, &[]).is_err());
}

#[test]
fn page_action_must_work_in_every_layout_in_the_selected_scope() {
    let (wheels, bindings) = fixture();
    let catalog = Catalog::new(&wheels, &bindings);
    for scope in [chrome(), ReplacementScope::All] {
        let mut draft = Draft::new(&wheels, 0, scope.clone(), &bindings).unwrap();
        draft.open_choices(1, &catalog).unwrap();
        draft.choose(0);
        draft.step = Step::Review;
        let result = build(&draft, &wheels, &bindings);
        if scope == ReplacementScope::All {
            assert!(result.unwrap_err().contains(chrome_links::PAGE_ONLY));
        } else {
            let copy = result.unwrap();
            assert_eq!(
                copy.app_overrides[0].slots[2].action,
                ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage))
            );
            assert_eq!(copy.app_overrides[1], wheels.wheels[0].app_overrides[1]);
        }
    }
}

#[test]
fn review_includes_scene_slots_inside_an_application_layout() {
    let (mut wheels, bindings) = fixture();
    let slots = &mut wheels.wheels[0].app_overrides[0].slots;
    crate::wheel_workspace::position_slots(slots);
    let mut special = slots[2].clone();
    special.scene = Some("browser".into());
    special.position = slots[3].position;
    slots.push(special);
    let scenes = |process: &str| {
        crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "browser": {"process_scope": {"allow": [process]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap()
    };
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft
        .open_choices(1, &Catalog::new(&wheels, &bindings))
        .unwrap();
    draft.choose(0);
    assert_eq!(draft.counts().replaced, 2);
    let preview = draft
        .build(&wheels, 0, &chrome(), &bindings, &scenes("chrome"), |_| {
            None
        })
        .unwrap();
    let slots = &preview.app_overrides[0].slots;
    assert_eq!(slots[5].scene.as_deref(), Some("browser"));
    assert_eq!(slots[5].action, slots[2].action);
    assert_eq!(slots[3], wheels.wheels[0].app_overrides[0].slots[3]);
    draft.step = Step::Review;
    let result = draft.build(&wheels, 0, &chrome(), &bindings, &scenes("code"), |_| None);
    assert!(result.unwrap_err().contains(chrome_links::PAGE_ONLY));
}

#[test]
fn selecting_an_item_on_the_second_page_survives_bulk_omission_and_review() {
    let mut wheels = Wheels::default();
    let source = &mut wheels.wheels[0];
    source.slots = (0..16)
        .map(|sector| WheelSlot {
            label: if sector == 15 {
                "搜索选中".into()
            } else {
                format!("外部 {sector}")
            },
            action: external(&sector.to_string(), Some("仅供核对")),
            position: Some(WheelPosition {
                ring: 0,
                sector,
                sectors: 16,
                half_step: false,
            }),
            scene: None,
        })
        .collect();
    for app in ["chrome.exe", "editor.exe", "reader.exe"] {
        source.copy_layout_to_application(None, app).unwrap();
    }
    source.app_overrides[2].slots.remove(0);
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &[]).unwrap();
    assert_eq!(draft.counts().remaining(), 63);
    let first = draft.scroll_id();
    draft.page = 1;
    assert_ne!(draft.scroll_id(), first);
    draft.open_choices(15, &Catalog::new(&wheels, &[])).unwrap();
    draft.choose(0);
    draft.set_omitted(None, true);
    assert_eq!(
        draft.counts(),
        Counts {
            replaced: 4,
            omitted: 59,
            ..Counts::default()
        }
    );
    draft.step = Step::Review;
    draft.set_omitted(None, false);
    let copy = build(&draft, &wheels, &[]).unwrap();
    for (_, slots) in layouts(&copy) {
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].position.unwrap().sector, 15);
        assert!(matches!(slots[0].action, ActionSpec::Selection(_)));
    }
    assert_eq!(
        layouts(&wheels.wheels[0])
            .map(|(_, s)| s.len())
            .sum::<usize>(),
        63
    );
}
