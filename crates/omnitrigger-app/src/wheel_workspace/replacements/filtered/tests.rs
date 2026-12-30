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
fn bulk_omission_and_undo_only_change_undecided_cells() {
    let (wheels, _) = fixture();
    let mut draft = Draft::new(&wheels, 0, chrome(), &[]).unwrap();
    assert_eq!(draft.bulk_counts(), (4, 0));
    draft.set_omitted(Some(0), false);
    draft.set_omitted(Some(1), true);
    assert_eq!(draft.bulk_counts(), (1, 0));
    draft.set_omitted(None, true);
    assert!(matches!(draft.rows[0].pick, Pick::ManualKeep));
    assert!(matches!(draft.rows[1].pick, Pick::Omit));
    assert_eq!(draft.bulk_counts(), (0, 1));
    let mut expected = wheels.wheels[0].app_overrides[0].clone();
    crate::wheel_workspace::position_slots(&mut expected.slots);
    expected.slots.remove(3);
    expected.slots.remove(2);
    assert_eq!(
        build(&draft, &wheels, &[]).unwrap().app_overrides[0],
        expected
    );

    draft.set_omitted(None, false);
    assert_eq!(draft.bulk_counts(), (1, 0));
    assert!(matches!(draft.rows[0].pick, Pick::ManualKeep));
    assert!(matches!(draft.rows[1].pick, Pick::Omit));
    draft.set_omitted(Some(1), true);
    assert!(matches!(draft.rows[1].pick, Pick::Keep));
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
fn preset_copy_prefers_native_actions_without_running_plugins_or_stored_steps() {
    // 每个布局都保留一个普通操作，便于核对省去其余外部项后的方位。
    let make_slot = |name: &str| WheelSlot {
        label: name.into(),
        action: external(name, None),
        scene: None,
        position: None,
    };
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    let mut ordinary = make_slot("提示");
    ordinary.action = ActionSpec::Notification;
    wheel.slots = vec![
        make_slot("搜索选中"),
        make_slot("打开网页"),
        make_slot("文件菜单"),
        ordinary,
    ];
    for process in [
        "chrome.exe",
        "code.exe",
        "reader.exe",
        "calc.exe",
        "mail.exe",
        "editor.exe",
        "paint.exe",
    ] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    let chrome_slots = &mut wheel.app_overrides[0].slots;
    chrome_slots[1] = make_slot("网页收藏");
    chrome_slots.extend(["空白页", "获取网址", "超链接md", "超链接两行"].map(make_slot));
    let mut saved = Wheels::default().wheels.remove(0);
    saved.id = "stored".into();
    saved.slots = chrome_slots.clone();
    for slot in &mut saved.slots {
        slot.action = ActionSpec::ShowSearch;
    }
    wheels.wheels.push(saved);
    let original = wheels.clone();
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    for (scope, connected, expected) in [
        (chrome(), false, 1),
        (chrome(), true, 5),
        (ReplacementScope::All, false, 15),
        (ReplacementScope::All, true, 19),
    ] {
        let mut draft = Draft::new(&wheels, 0, scope.clone(), &[]).unwrap();
        let available = |action: &ActionSpec| {
            assert!(matches!(
                action,
                ActionSpec::Selection(_) | ActionSpec::Browser(_)
            ));
            connected || !chrome_links::uses_connector(action)
        };
        assert_eq!(
            draft
                .preselect(PresetKind::Native, &catalog, &scenes, available)
                .unwrap(),
            expected
        );
        assert_eq!(
            draft
                .preselect(PresetKind::Native, &catalog, &scenes, available)
                .unwrap(),
            0
        );
        assert_eq!(draft.preset_count(PresetKind::Native), expected);
        draft.set_omitted(None, true);
        let copy = build(&draft, &wheels, &[]).unwrap();
        let mut total = 0;
        for (layout, slots) in layouts(&copy) {
            if !matches!(scope, ReplacementScope::All) && layout != Some("chrome.exe") {
                assert_eq!(
                    slots,
                    layouts(&wheels.wheels[0])
                        .find(|(name, _)| *name == layout)
                        .unwrap()
                        .1
                );
                continue;
            }
            for slot in slots {
                match &slot.action {
                    ActionSpec::Notification => continue,
                    ActionSpec::Selection(_) => {}
                    ActionSpec::Browser(_) => assert!(connected && layout == Some("chrome.exe")),
                    _ => panic!("预选不得复用同名自定动作或留下待省去的外部调用"),
                }
                assert_eq!(
                    catalog::native_action(&slot.label).as_ref(),
                    Some(&slot.action)
                );
                total += 1;
            }
        }
        assert_eq!(total, expected);
        assert_eq!(wheels, original);
    }
}

#[test]
fn preset_review_never_accepts_a_different_saved_action_with_the_same_label() {
    let (mut wheels, mut bindings) = fixture();
    let item = &mut wheels.wheels[0].app_overrides[0].slots[2];
    item.label = "空白页".into();
    bindings[0].message = item.label.clone();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    let row = &mut draft.rows[1];
    let saved = catalog.choices(&row.group).remove(0);
    assert!(saved.from_binding);
    row.pick = Pick::Preset(PresetKind::Native, Rc::new(saved));
    assert!(build(&draft, &wheels, &bindings).is_err());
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

#[test]
fn rejoining_preserves_uniform_choices_and_cannot_erase_individual_decisions() {
    let (wheels, bindings) = fixture();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &bindings).unwrap();
    draft.open_cells(1, &catalog).unwrap();
    draft.back();
    draft.rejoin(1);
    assert!(matches!(draft.rows[1].pick, Pick::Keep));
    draft.open_cells(1, &catalog).unwrap();
    draft.set_omitted(Some(0), true);
    draft.back();
    draft.rejoin(1);
    assert_eq!(draft.rows[1].decisions().len(), 3);
    draft.open_cells(1, &catalog).unwrap();
    draft.set_omitted(None, true);
    draft.open_choices(1, &catalog).unwrap();
    draft.choose(0);
    draft.back();
    draft.rejoin(1);
    assert_eq!(draft.counts().replaced, 1);
    draft.open_cells(1, &catalog).unwrap();
    draft.set_omitted(Some(1), true);
    draft.back();
    draft.rejoin(1);
    // 三格同为省去，但最后一格仍能批量撤销，不能合并为手动决定。
    assert!(matches!(draft.rows[1].pick, Pick::Individual(_)));
    draft.set_omitted(Some(1), false);
    assert_eq!(draft.bulk_counts(), (9, 1));
    draft.open_cells(1, &catalog).unwrap();
    draft.set_omitted(Some(2), true);
    assert!(matches!(draft.selection()[2].pick, Pick::Omit));
    draft.back();
    draft.rejoin(1);
    assert!(matches!(draft.rows[1].pick, Pick::Omit));
    draft.set_omitted(None, false);
    assert_eq!(draft.counts().omitted, 3);
}

#[test]
fn regrouping_bulk_omissions_keeps_them_reversible_within_each_scope() {
    let (wheels, _) = fixture();
    let catalog = Catalog::new(&wheels, &[]);
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &[]).unwrap();
    draft.set_omitted(None, true);
    draft.open_cells(0, &catalog).unwrap();
    assert_eq!(draft.bulk_counts(), (0, 6));
    assert!(draft
        .selection()
        .iter()
        .all(|row| matches!(row.pick, Pick::BulkOmit)));
    draft.back();
    draft.rejoin(0);
    assert!(matches!(draft.rows[0].pick, Pick::BulkOmit));
    assert_eq!(draft.bulk_counts(), (0, 12));
    draft.open_cells(0, &catalog).unwrap();
    draft.set_omitted(None, false);
    assert_eq!(draft.bulk_counts(), (6, 0));
    draft.back();
    assert_eq!(draft.bulk_counts(), (6, 6));
    draft.set_omitted(None, false);
    assert_eq!(draft.bulk_counts(), (12, 0));
    assert_eq!(draft.counts().changed(), 0);
}

#[test]
fn only_the_chrome_cell_can_be_replaced_after_splitting_a_mixed_group() {
    let (wheels, bindings) = fixture();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &bindings).unwrap();
    draft.open_choices(1, &catalog).unwrap();
    draft.choose(0);
    assert!(build(&draft, &wheels, &bindings)
        .unwrap_err()
        .contains(chrome_links::PAGE_ONLY));

    // 整组先选省去，拆开仍保留决定。只给 Chrome 的原格子指定替换。
    draft.set_omitted(Some(1), true);
    draft.open_cells(1, &catalog).unwrap();
    assert_eq!(draft.selection().len(), 3);
    assert!(draft
        .selection()
        .iter()
        .all(|row| matches!(row.pick, Pick::Omit)));
    draft.open_choices(1, &catalog).unwrap();
    draft.choose(0);
    assert!(matches!(draft.step, Step::Cells(1)));
    draft.set_omitted(Some(0), false);
    draft.back();
    let copy = build(&draft, &wheels, &bindings).unwrap();
    let collect = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
    assert_eq!(copy.slots, wheels.wheels[0].slots);
    assert_eq!(copy.app_overrides[0].slots[2].action, collect);
    let mut expected_code = wheels.wheels[0].app_overrides[1].clone();
    crate::wheel_workspace::position_slots(&mut expected_code.slots);
    expected_code.slots.remove(2);
    assert_eq!(copy.app_overrides[1], expected_code);

    draft.set_omitted(None, true);
    assert_eq!(draft.bulk_counts(), (0, 9));
    let guarded = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(guarded.slots.len(), 2);
    assert_eq!(guarded.slots[0].action, wheels.wheels[0].slots[2].action);
    assert_eq!(guarded.slots[0].position.unwrap().sector, 2);
    draft.set_omitted(None, false);
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), copy);

    // 明确解除通用格的手动保留后，再批量省去其余项。
    draft.open_cells(1, &catalog).unwrap();
    draft.set_omitted(Some(0), false);
    draft.back();
    draft.set_omitted(None, true);
    assert_eq!(
        draft.counts(),
        Counts {
            omitted: 11,
            replaced: 1,
            ..Counts::default()
        }
    );
    let minimal = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(minimal.slots.len(), 1);
    assert_eq!(minimal.app_overrides[1].slots.len(), 1);
    let chrome_slots = &minimal.app_overrides[0].slots;
    assert_eq!(chrome_slots.len(), 2);
    assert_eq!(chrome_slots[0].action, collect);
    assert_eq!(chrome_slots[0].position.unwrap().sector, 2);
}

#[test]
fn blank_page_rechecks_the_selected_scene_and_connector_when_copying() {
    let (mut wheels, bindings) = fixture();
    let wheel = &mut wheels.wheels[0];
    wheel.slots[2].label = "打开空白页".into();
    for app in &mut wheel.app_overrides {
        app.slots[2].label.clone_from(&wheel.slots[2].label);
    }
    let chrome_slots = &mut wheel.app_overrides[0].slots;
    crate::wheel_workspace::position_slots(chrome_slots);
    chrome_slots[2].scene = Some("browser".into());
    let scenes = |process| {
        let definitions = serde_json::from_value(serde_json::json!({
            "browser": {"process_scope": {"allow": [process]}}
        }))
        .unwrap();
        crate::scenes::compile(&definitions, &crate::app_sets::AppSets::new()).unwrap()
    };
    let allowed = scenes("chrome");
    let all = ReplacementScope::All;
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, all.clone(), &bindings).unwrap();
    draft.open_choices(1, &catalog).unwrap();
    draft.choose(0);
    let preview = |draft: &Draft, scenes: &CompiledScenes| {
        draft.build(&wheels, 0, &all, &bindings, scenes, |_| None)
    };
    assert!(preview(&draft, &allowed)
        .unwrap_err()
        .contains(chrome_links::PAGE_ONLY));
    draft.open_cells(1, &catalog).unwrap();
    draft.set_omitted(Some(0), false);
    draft.set_omitted(Some(2), false);
    draft.back();
    draft.step = Step::Review;
    assert!(preview(&draft, &scenes("code"))
        .unwrap_err()
        .contains(chrome_links::PAGE_ONLY));
    let error = draft
        .build(&wheels, 0, &all, &bindings, &allowed, |action| {
            chrome_links::uses_connector(action).then(|| "连接器已停用".into())
        })
        .unwrap_err();
    assert!(error.contains("连接器已停用"));
    let mut expected = wheels.wheels[0].clone();
    expected.id.clone_from(&draft.id);
    expected.name.clone_from(&draft.name);
    expected.app_overrides[0].slots[2].action = chrome_links::BLANK.action();
    assert_eq!(preview(&draft, &allowed).unwrap(), expected);
}

#[test]
fn identical_labels_and_calls_can_keep_omit_and_replace_in_one_application() {
    let (mut wheels, bindings) = fixture();
    let slots = &mut wheels.wheels[0].app_overrides[0].slots;
    slots[1] = slots[0].clone();
    crate::wheel_workspace::position_slots(slots);
    slots.push(WheelSlot {
        scene: Some("browser".into()),
        ..slots[0].clone()
    });
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "browser": {"process_scope": {"allow": ["chrome"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft.open_cells(0, &catalog).unwrap();
    draft.set_omitted(Some(1), true);
    draft.open_choices(2, &catalog).unwrap();
    draft.choose(0);
    draft.back();
    draft.step = Step::Review;
    let preview = |draft: &Draft| draft.build(&wheels, 0, &chrome(), &bindings, &scenes, |_| None);
    let mut expected = wheels.wheels[0].clone();
    expected.id.clone_from(&draft.id);
    expected.name.clone_from(&draft.name);
    let chrome_slots = &mut expected.app_overrides[0].slots;
    chrome_slots[5].action = ActionSpec::ShowSearch;
    chrome_slots.remove(1);
    assert_eq!(preview(&draft).unwrap(), expected);

    // 标签和调用均相同，也不能将替换重定向到原来要保留的普通格。
    let Pick::Individual(rows) = &mut draft.rows[0].pick else {
        panic!()
    };
    rows[2].group.cells[0] = Cell { layout: 1, slot: 0 };
    assert!(preview(&draft).is_err());
}

#[test]
fn a_siblings_alias_cannot_supply_a_cell_candidate_or_silently_change_a_pick() {
    let (wheels, bindings) = fixture();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft.open_choices(0, &catalog).unwrap();
    draft.choose(0);
    let grouped = build(&draft, &wheels, &bindings).unwrap();
    assert!(draft.open_cells(0, &catalog).is_err());
    assert!(matches!(draft.step, Step::Select));
    assert!(matches!(draft.rows[0].pick, Pick::Replace(_)));
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), grouped);

    draft.set_omitted(Some(0), false);
    draft.open_cells(0, &catalog).unwrap();
    assert!(catalog.choices(&draft.selection()[1].group).is_empty());
    draft.open_choices(0, &catalog).unwrap();
    draft.choose(0);
    draft.back();
    draft.step = Step::Review;
    let preview = build(&draft, &wheels, &bindings).unwrap();
    let slots = &preview.app_overrides[0].slots;
    assert_eq!(slots[0].action, ActionSpec::ShowSearch);
    assert_eq!(slots[1], wheels.wheels[0].app_overrides[0].slots[1]);
    let mut changed = bindings.clone();
    changed[0].spec.id += 1;
    assert!(build(&draft, &wheels, &changed).is_err());
    let mut moved = wheels.clone();
    moved.wheels[0].app_overrides[0].slots.swap(0, 1);
    assert!(build(&draft, &moved, &bindings).is_err());
}

#[test]
fn split_pages_preserve_the_selected_cell_and_review_every_decision() {
    let mut wheels = Wheels::default();
    // 前一页的调用各不相同，第二页的一组本身又跨两页。
    wheels.wheels[0].slots = (0..=2 * PAGE_SIZE)
        .map(|i| WheelSlot {
            label: if i >= PAGE_SIZE {
                "搜索选中".into()
            } else {
                format!("外部 {i}")
            },
            action: external(&i.min(PAGE_SIZE).to_string(), None),
            position: Some(WheelPosition {
                ring: (i / 16) as u8,
                sector: (i % 16) as u8,
                sectors: 16,
                half_step: false,
            }),
            scene: None,
        })
        .collect();
    let catalog = Catalog::new(&wheels, &[]);
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &[]).unwrap();
    draft.page = 1;
    assert_eq!(draft.bulk_counts(), (2 * PAGE_SIZE + 1, 0));
    draft.open_cells(PAGE_SIZE, &catalog).unwrap();
    assert_eq!((draft.page, draft.pages()), (0, 2));
    draft.page = 1;
    assert_eq!(draft.bulk_counts(), (PAGE_SIZE + 1, 0));
    draft.set_omitted(None, true);
    assert_eq!(draft.bulk_counts(), (0, PAGE_SIZE + 1));
    assert_eq!(draft.counts().omitted, PAGE_SIZE + 1);
    draft.open_choices(PAGE_SIZE, &catalog).unwrap();
    draft.set_omitted(None, false);
    draft.back();
    assert_eq!(draft.bulk_counts(), (0, PAGE_SIZE + 1));
    assert_eq!(draft.page, 1);
    assert!(matches!(draft.step, Step::Cells(PAGE_SIZE)));
    draft.open_choices(PAGE_SIZE, &catalog).unwrap();
    draft.choose(0);
    assert_eq!(draft.page, 1);
    draft.set_omitted(None, false);
    assert_eq!(draft.counts().omitted, 0);
    assert_eq!(draft.counts().replaced, 1);
    draft.back();
    assert_eq!((draft.page, draft.pages()), (1, 2));
    draft.set_omitted(None, true);
    assert_eq!(draft.counts().omitted, 2 * PAGE_SIZE);
    draft.set_omitted(None, false);
    assert_eq!(draft.counts().kept, 2 * PAGE_SIZE);
    // 第一页手动锁定的省去项不会被第二页的批量撤销恢复。
    draft.page = 0;
    draft.set_omitted(None, true);
    draft.set_omitted(Some(0), true);
    draft.page = 1;
    assert_eq!(draft.bulk_counts(), (0, 2 * PAGE_SIZE - 1));
    draft.set_omitted(None, false);
    assert_eq!(draft.bulk_counts(), (2 * PAGE_SIZE - 1, 0));
    assert!(matches!(draft.rows[0].pick, Pick::Omit));
    draft.set_omitted(None, true);
    draft.start_review(&build(&draft, &wheels, &[]).unwrap());
    assert_eq!(draft.row_count(), 2 * PAGE_SIZE + 1);
    assert_eq!(draft.pages(), 3);
    let first = draft.page_position();
    assert!(!draft.turn_page(first, false));
    assert!(draft.turn_page(first, true));
    assert!(!draft.turn_page(first, true));
    assert!(!draft.can_save());
    assert!(draft.turn_page(draft.page_position(), true));
    assert!(!draft.turn_page(draft.page_position(), true));
    assert!(draft.can_save());
    draft.set_omitted(None, false);
    let copy = build(&draft, &wheels, &[]).unwrap();
    assert_eq!(copy.slots.len(), 1);
    assert_eq!(
        copy.slots[0].position,
        wheels.wheels[0].slots[2 * PAGE_SIZE].position
    );
    assert!(matches!(copy.slots[0].action, ActionSpec::Selection(_)));
    draft.back();
    assert!(matches!(draft.step, Step::Select));
    assert_eq!(draft.page, 1);
}

#[test]
fn presets_follow_each_original_label_layout_and_hidden_scene() {
    let (mut wheels, bindings) = fixture();
    let wheel = &mut wheels.wheels[0];
    let slots = &mut wheel.app_overrides[0].slots;
    crate::wheel_workspace::position_slots(slots);
    slots[0].label = "打开空白页".into();
    slots[1].label = "搜索选中".into();
    slots.push(WheelSlot {
        scene: Some("editor".into()),
        ..slots[0].clone()
    });
    wheel.app_overrides[1].slots[0].label = "打开空白页".into();
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "editor": {"process_scope": {"allow": ["code"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let all = ReplacementScope::All;
    let mut draft = Draft::new(&wheels, 0, all.clone(), &bindings).unwrap();
    let catalog = Catalog::new(&wheels, &bindings);
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
            .unwrap(),
        2
    );
    assert!(matches!(draft.rows[0].pick, Pick::Individual(_)));
    // 同一调用的其他别名、自定义查询、网页收藏以及不适用的网页格都保持原样。
    let mut expected = wheels.wheels[0].clone();
    expected.id.clone_from(&draft.id);
    expected.name.clone_from(&draft.name);
    let slots = &mut expected.app_overrides[0].slots;
    slots[0].action = chrome_links::BLANK.action();
    slots[1].action = ActionSpec::Selection(crate::selection_actions::SelectionAction::search());
    let copy = draft
        .build(&wheels, 0, &all, &bindings, &scenes, |_| None)
        .unwrap();
    assert_eq!(copy, expected);
    draft.undo_presets(PresetKind::Native);
    assert!(matches!(draft.rows[0].pick, Pick::Keep));
    assert_eq!(draft.counts().changed(), 0);
}

#[test]
fn undoing_presets_preserves_explicit_keeps_omissions_and_manual_reselection() {
    let (mut wheels, _) = fixture();
    for slot in &mut wheels.wheels[0].app_overrides[0].slots[..4] {
        slot.label = "搜索选中".into();
        slot.action = external("same", None);
    }
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    let mut draft = Draft::new(&wheels, 0, chrome(), &[]).unwrap();
    draft.open_cells(0, &catalog).unwrap();
    draft.set_omitted(Some(0), false);
    draft.set_omitted(Some(1), true);
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
            .unwrap(),
        2
    );
    draft.open_choices(2, &catalog).unwrap();
    draft.choose(0);
    assert_eq!(draft.preset_count(PresetKind::Native), 1);
    draft.back();
    assert_eq!(draft.bulk_counts(), (0, 0));
    draft.set_omitted(None, true);
    draft.set_omitted(None, false);
    assert_eq!(draft.preset_count(PresetKind::Native), 1);
    draft.undo_presets(PresetKind::Native);
    draft.open_cells(0, &catalog).unwrap();
    assert!(matches!(draft.selection()[0].pick, Pick::ManualKeep));
    assert!(matches!(draft.selection()[1].pick, Pick::Omit));
    assert!(matches!(draft.selection()[2].pick, Pick::Replace(_)));
    assert!(matches!(draft.selection()[3].pick, Pick::Keep));
    draft.set_omitted(Some(0), false);
    assert!(matches!(draft.selection()[0].pick, Pick::Keep));
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
            .unwrap(),
        2
    );
    assert_eq!(draft.counts().replaced, 3);
    assert_eq!(draft.counts().omitted, 1);
}

#[test]
fn changing_search_site_only_retargets_automatic_choices_and_future_searches() {
    use crate::selection_actions::SelectionAction;
    use PresetKind::Native;
    use SearchSite::{Google, GoogleHk};
    let google = ActionSpec::Selection(Google.action());
    let hk = ActionSpec::Selection(GoogleHk.action());
    let custom = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
        url: format!("{}&custom=1", GoogleHk.template()),
    });
    let (mut wheels, mut bindings) = fixture();
    let app = &mut wheels.wheels[0].app_overrides[0];
    app.slots = (0..8)
        .map(|index| WheelSlot {
            label: if index == 6 {
                "打开网页"
            } else {
                "搜索选中"
            }
            .into(),
            action: if index == 7 {
                custom.clone()
            } else {
                external("same", None)
            },
            position: None,
            scene: None,
        })
        .collect();
    bindings[0].message = "搜索选中".into();
    bindings[0].action = hk.clone();
    let original = wheels.clone();
    let scenes = CompiledScenes::default();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft.set_app_only(true, &wheels, &bindings).unwrap();
    let catalog = Catalog::new(&wheels, &bindings).for_filter(Google);
    assert_eq!(
        draft
            .pending_presets(Native, &catalog, &scenes, |_| true)
            .search,
        6
    );
    assert_eq!(
        draft
            .preselect(Native, &catalog, &scenes, |_| true)
            .unwrap(),
        7
    );
    draft.open_cells(0, &catalog).unwrap();
    assert!(draft.set_search_site(GoogleHk, &wheels, &bindings).is_err());
    for (index, action) in [(1, &google), (2, &custom)] {
        draft.open_choices(index, &catalog).unwrap();
        let Step::Candidates { choices, .. } = &draft.step else {
            panic!()
        };
        assert_eq!(choices.len(), 3);
        draft.choose(choices.iter().position(|c| c.action == *action).unwrap());
    }
    draft.set_omitted(Some(3), false);
    draft.set_omitted(Some(4), true);
    draft.set_omitted(Some(5), true);
    draft.set_omitted(Some(5), true);
    draft.set_omitted(None, true);
    draft.back();
    assert_eq!(draft.search_preset_count(), 1);
    draft.set_search_site(GoogleHk, &wheels, &bindings).unwrap();
    let catalog = Catalog::new(&wheels, &bindings).for_filter(GoogleHk);
    assert!(
        draft.rows[0].decisions()[0]
            .pick
            .replacement()
            .unwrap()
            .from_binding
    );
    assert!(matches!(
        draft.rows[0].decisions()[3].pick,
        Pick::ManualKeep
    ));
    assert!(matches!(draft.rows[0].decisions()[4].pick, Pick::Omit));
    assert!(matches!(draft.rows[0].decisions()[5].pick, Pick::BulkOmit));
    draft.set_omitted(None, false);
    assert_eq!(
        draft
            .pending_presets(Native, &catalog, &scenes, |_| true)
            .search,
        1
    );
    assert_eq!(
        draft
            .preselect(Native, &catalog, &scenes, |_| true)
            .unwrap(),
        1
    );
    assert_eq!(draft.search_preset_count(), 2);
    let copy = build(&draft, &wheels, &bindings).unwrap();
    let slots = &copy.app_overrides[0].slots;
    assert_eq!(slots.len(), 7);
    assert_eq!(slots[0].action, hk);
    assert_eq!(slots[1].action, google);
    assert_eq!(slots[2].action, custom);
    assert!(matches!(slots[3].action, ActionSpec::External(_)));
    assert_eq!(slots[4].action, hk);
    assert_eq!(
        slots[5].action,
        ActionSpec::Selection(SelectionAction::OpenLinks {})
    );
    assert_eq!(slots[6].action, custom);
    draft.start_review(&copy);
    assert!(draft.set_search_site(Google, &wheels, &bindings).is_err());
    assert_eq!(draft.search_site, GoogleHk);
    draft.back();
    let mut changed = bindings.clone();
    changed[0].spec.id += 1;
    assert!(build(&draft, &wheels, &changed).is_err());
    assert!(draft.set_search_site(Google, &wheels, &changed).is_err());
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), copy);
    draft.set_app_only(false, &wheels, &bindings).unwrap();
    draft.undo_presets(Native);
    assert_eq!(draft.search_preset_count(), 0);
    assert_eq!(
        draft
            .preselect(Native, &catalog, &scenes, |_| true)
            .unwrap(),
        3
    );
    let full = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(full.app_overrides[0], copy.app_overrides[0]);
    assert_eq!(full.app_overrides[1], wheels.wheels[0].app_overrides[1]);
    assert_eq!(wheels, original);
    assert_eq!(bindings[0].action, hk);
}

#[test]
fn search_switch_preserves_manual_site_when_a_group_splits_and_rejoins() {
    use SearchSite::{Google, GoogleHk};
    let (mut wheels, _) = fixture();
    let app = &mut wheels.wheels[0].app_overrides[0];
    for slot in &mut app.slots[..2] {
        slot.label = "搜索选中".into();
    }
    let group = chrome().external_groups(&wheels.wheels[0]).remove(0);
    let normal = Catalog::new(&wheels, &[]);
    assert_eq!(normal.choices(&group).len(), 1);
    let filtered = normal.for_filter(GoogleHk);
    assert_eq!(filtered.choices(&group).len(), 2);
    assert!(filtered
        .preset_hint(PresetKind::Native, "搜索选中", 1)
        .is_none());
    assert_eq!(
        filtered.preset_hint(PresetKind::Native, "搜索选中", 2),
        Some(ActionSpec::Selection(GoogleHk.action()))
    );
    let mut draft = Draft::new(&wheels, 0, chrome(), &[]).unwrap();
    draft.set_search_site(GoogleHk, &wheels, &[]).unwrap();
    draft
        .preselect(
            PresetKind::Native,
            &filtered,
            &CompiledScenes::default(),
            |_| true,
        )
        .unwrap();
    assert_eq!(draft.search_preset_count(), 2);
    draft.open_cells(0, &filtered).unwrap();
    draft.open_choices(0, &filtered).unwrap();
    draft.choose(1);
    draft.back();
    draft.set_search_site(Google, &wheels, &[]).unwrap();
    draft.rejoin(0);
    assert_eq!(draft.search_preset_count(), 1);
    let copy = build(&draft, &wheels, &[]).unwrap();
    assert_eq!(
        copy.app_overrides[0].slots[0].action,
        ActionSpec::Selection(GoogleHk.action())
    );
    assert_eq!(
        copy.app_overrides[0].slots[1].action,
        ActionSpec::Selection(Google.action())
    );
}

#[test]
fn preset_and_undo_span_pages_but_respect_the_current_group_and_layout() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.slots = (0..=2 * PAGE_SIZE)
        .map(|i| WheelSlot {
            label: "搜索选中".into(),
            action: external(&i.min(PAGE_SIZE).to_string(), None),
            position: Some(WheelPosition {
                ring: (i / 16) as u8,
                sector: (i % 16) as u8,
                sectors: 16,
                half_step: false,
            }),
            scene: None,
        })
        .collect();
    wheel.copy_layout_to_application(None, "code.exe").unwrap();
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::Current(None), &[]).unwrap();
    draft.page = 1;
    let total = 2 * PAGE_SIZE + 1;
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
            .unwrap(),
        total
    );
    assert_eq!(draft.preset_count(PresetKind::Native), total);
    draft
        .set_search_site(SearchSite::GoogleHk, &wheels, &[])
        .unwrap();
    let catalog = Catalog::new(&wheels, &[]).for_filter(draft.search_site);
    let hk = ActionSpec::Selection(SearchSite::GoogleHk.action());
    assert!(build(&draft, &wheels, &[])
        .unwrap()
        .slots
        .iter()
        .all(|slot| slot.action == hk));
    draft.open_cells(PAGE_SIZE, &catalog).unwrap();
    draft.page = 1;
    assert_eq!(draft.preset_count(PresetKind::Native), PAGE_SIZE + 1);
    draft.undo_presets(PresetKind::Native);
    assert_eq!(draft.preset_count(PresetKind::Native), 0);
    draft.back();
    assert!(matches!(draft.rows[PAGE_SIZE].pick, Pick::Individual(_)));
    assert_eq!(draft.preset_count(PresetKind::Native), PAGE_SIZE);
    let copy = build(&draft, &wheels, &[]).unwrap();
    assert_eq!(copy.app_overrides, wheels.wheels[0].app_overrides);
    assert_eq!(copy.slots[PAGE_SIZE..], wheels.wheels[0].slots[PAGE_SIZE..]);
}

#[test]
fn preset_review_rejects_changed_candidate_source_and_lost_connector() {
    let (mut wheels, mut bindings) = fixture();
    wheels.wheels[0].app_overrides[0].slots[2].label = "打开空白页".into();
    bindings[0].message = "打开空白页".into();
    bindings[0].action = chrome_links::BLANK.action();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    let catalog = Catalog::new(&wheels, &bindings);
    let scenes = CompiledScenes::default();
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |a| {
                !chrome_links::uses_connector(a)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
            .unwrap(),
        1
    );
    let preview = build(&draft, &wheels, &bindings).unwrap();
    draft.step = Step::Review;
    let mut other = bindings.clone();
    other[0].spec.id += 1;
    assert!(build(&draft, &wheels, &other).is_err());
    assert!(draft
        .build(&wheels, 0, &chrome(), &bindings, &scenes, |action| {
            chrome_links::uses_connector(action).then(|| "连接器已停用".into())
        })
        .is_err());
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), preview);
}

#[test]
fn link_and_draft_presets_follow_each_chrome_cell_without_spreading_to_other_layouts() {
    let (mut wheels, _) = fixture();
    let wheel = &mut wheels.wheels[0];
    for slots in std::iter::once(&mut wheel.slots)
        .chain(wheel.app_overrides.iter_mut().map(|app| &mut app.slots))
    {
        slots[4].label = "收藏网页链接".into();
        slots[4].action = slots[2].action.clone();
    }
    let scenes = CompiledScenes::default();
    let catalog = Catalog::new(&wheels, &[]);
    let all = ReplacementScope::All;
    let mut draft = Draft::new(&wheels, 0, all.clone(), &[]).unwrap();
    assert_eq!(
        draft.eaclip_matches(&scenes),
        [(Verb::CollectPage, 1), (Verb::SavePageLink, 1)]
    );
    let kind = PresetKind::EaClip;
    assert_eq!(
        draft
            .pending_presets(kind, &catalog, &scenes, |_| true)
            .ready,
        2
    );
    assert_eq!(
        draft.preselect(kind, &catalog, &scenes, |_| true).unwrap(),
        2
    );
    let mut expected = wheels.wheels[0].clone();
    expected.id.clone_from(&draft.id);
    expected.name.clone_from(&draft.name);
    let slots = &mut expected.app_overrides[0].slots;
    slots[2].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
    slots[4].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SavePageLink));
    assert_eq!(build(&draft, &wheels, &[]).unwrap(), expected);
    draft.step = Step::Review;
    assert!(draft
        .build(&wheels, 0, &all, &[], &scenes, |action| {
            (eaclip_choice(action) == Some(Verb::SavePageLink)).then(|| "链接不可用".into())
        })
        .is_err());
}

#[test]
fn category_menus_and_clipboard_search_require_manual_choice_even_with_matching_saved_actions() {
    for verb in [
        Verb::ClipboardMenu,
        Verb::WindowMenu,
        Verb::SearchClipboard,
        Verb::TextMenu,
    ] {
        let (mut wheels, mut bindings) = fixture();
        let name = verb.wheel_label();
        let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
        let slots = &mut wheels.wheels[0].slots;
        slots[0].label = name.into();
        slots[1].label = name.into();
        slots[2].label = "同名别称".into();
        slots[4].label = name.into();
        slots[4].action = action.clone();
        bindings[0].message = "同名别称".into();
        bindings[0].action = action.clone();
        let catalog = Catalog::new(&wheels, &bindings);
        let scope = ReplacementScope::Current(None);
        let mut draft = Draft::new(&wheels, 0, scope, &bindings).unwrap();
        let scenes = CompiledScenes::default();
        let kind = PresetKind::EaClip;
        assert!(draft.eaclip_matches(&scenes).is_empty());
        assert!(!catalog.has_choice_for_label("同名别称"));
        assert_eq!(
            draft
                .pending_presets(kind, &catalog, &scenes, |_| true)
                .ready,
            0
        );
        assert_eq!(
            draft.preselect(kind, &catalog, &scenes, |_| true).unwrap(),
            0
        );
        assert!(draft.rows.iter().all(|row| matches!(row.pick, Pick::Keep)));
        draft.open_choices(0, &catalog).unwrap();
        draft.choose(0);
        let copy = build(&draft, &wheels, &bindings).unwrap();
        assert_eq!(copy.slots[0].action, action);
        assert_eq!(copy.slots[1].action, action);
        assert_eq!(copy.slots[2..], wheels.wheels[0].slots[2..]);
        assert_eq!(copy.app_overrides, wheels.wheels[0].app_overrides);
    }
}

#[test]
fn manual_favorites_are_never_inferred_from_an_old_name_or_a_saved_action() {
    for verb in [Verb::SaveSelectedFiles, Verb::SaveTypedLink] {
        check_manual_favorite(verb);
    }
}

fn check_manual_favorite(verb: Verb) {
    let (mut wheels, mut bindings) = fixture();
    let name = verb.wheel_label();
    let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
    let slots = &mut wheels.wheels[0].slots;
    slots[0].label = name.into();
    slots[1].label = name.into();
    slots[2].label = name.into();
    slots[2].action = action.clone();
    bindings[0].message = name.into();
    bindings[0].action = action;
    let scope = ReplacementScope::Current(None);
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, scope, &bindings).unwrap();
    let scenes = CompiledScenes::default();
    assert!(draft.eaclip_matches(&scenes).is_empty());
    assert!(catalog.choices(&draft.rows[0].group).is_empty());
    assert_eq!(
        draft
            .preselect(PresetKind::EaClip, &catalog, &scenes, |_| true)
            .unwrap(),
        0
    );
}

#[test]
fn eaclip_presets_require_exact_commands_and_recheck_availability() {
    let names = [
        ("新建笔记", Verb::NewNote),
        ("搜索收藏", Verb::SearchFavorites),
        ("打开收藏", Verb::OpenFavorites),
        ("文件菜单", Verb::FileMenu),
        ("书签菜单", Verb::Bookmarks),
        ("重开", Verb::Reopen),
        ("选中收藏", Verb::CollectSelection),
        ("网页收藏", Verb::CollectPage),
    ];
    let (mut wheels, _) = fixture();
    wheels.wheels[0].app_overrides[0].slots = names
        .into_iter()
        .map(|(label, _)| WheelSlot {
            label: label.into(),
            action: external(label, None),
            position: None,
            scene: None,
        })
        .collect();
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    let mut draft = Draft::new(&wheels, 0, chrome(), &[]).unwrap();
    let kind = PresetKind::EaClip;
    assert_eq!(
        draft.preselect(kind, &catalog, &scenes, |_| false).unwrap(),
        0
    );
    assert_eq!(
        draft.preselect(kind, &catalog, &scenes, |_| true).unwrap(),
        8
    );
    let preview = build(&draft, &wheels, &[]).unwrap();
    for (slot, (_, verb)) in preview.app_overrides[0].slots.iter().zip(names) {
        assert_eq!(
            slot.action,
            ActionSpec::Plugin(PluginActionRef::eaclip(verb))
        );
    }
    draft.step = Step::Review;
    assert!(draft
        .build(&wheels, 0, &chrome(), &[], &scenes, |action| {
            (eaclip_choice(action) == Some(Verb::CollectSelection)).then(|| "EaClip 已停用".into())
        })
        .is_err());
    draft.back();
    draft.undo_presets(kind);
    assert_eq!(draft.counts().changed(), 0);
}

#[test]
fn eaclip_presets_reject_aliases_wrong_verbs_and_changed_parameters() {
    let (mut wheels, mut bindings) = fixture();
    let slots = &mut wheels.wheels[0].app_overrides[0].slots;
    slots[0].label = "云笔记".into();
    slots[1].label = "重开其他窗口".into();
    slots[2].label = "重开".into();
    bindings[0].message = "重开".into();
    bindings[0].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::NewNote));
    slots[4].label = "云笔记".into();
    slots[4].action = bindings[0].action.clone();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    let kind = PresetKind::EaClip;
    assert_eq!(
        draft
            .preselect(kind, &catalog, &CompiledScenes::default(), |_| true)
            .unwrap(),
        1
    );
    let copy = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(
        eaclip_choice(&copy.app_overrides[0].slots[2].action),
        Some(Verb::Reopen)
    );
    let row = &mut draft.rows[1];
    let mut altered = row.pick.replacement().unwrap().clone();
    let saved = catalog.choices(&row.group).remove(0);
    assert!(saved.from_binding);
    row.pick = Pick::Preset(kind, Rc::new(saved));
    assert!(build(&draft, &wheels, &bindings).is_err());
    let ActionSpec::Plugin(reference) = &mut altered.action else {
        panic!()
    };
    reference.parameters.insert("line".into(), "other".into());
    draft.rows[1].pick = Pick::Preset(kind, Rc::new(altered));
    assert!(build(&draft, &wheels, &bindings).is_err());
}

#[test]
fn presets_of_either_kind_leave_the_other_kind_and_manual_choices_intact() {
    use PresetKind::{EaClip, Native};
    let (mut wheels, _) = fixture();
    let slots = &mut wheels.wheels[0].app_overrides[0].slots;
    for (slot, name) in slots
        .iter_mut()
        .zip(["搜索选中", "文件菜单", "重开", "新建笔记"])
    {
        slot.label = name.into();
        slot.action = external("same", None);
    }
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    for (first, second) in [(Native, EaClip), (EaClip, Native)] {
        let mut draft = Draft::new(&wheels, 0, chrome(), &[]).unwrap();
        for kind in [first, second] {
            draft.preselect(kind, &catalog, &scenes, |_| true).unwrap();
        }
        assert_eq!(draft.preset_count(Native), 1);
        assert_eq!(draft.preset_count(EaClip), 3);
        let both = build(&draft, &wheels, &[]).unwrap();
        assert!(matches!(
            both.app_overrides[0].slots[0].action,
            ActionSpec::Selection(_)
        ));
        assert_eq!(
            eaclip_choice(&both.app_overrides[0].slots[3].action),
            Some(Verb::NewNote)
        );
        draft.open_cells(0, &catalog).unwrap();
        draft.open_choices(1, &catalog).unwrap();
        draft.choose(0);
        draft.set_omitted(Some(2), false);
        draft.back();
        draft.undo_presets(first);
        assert_eq!(draft.preset_count(second), 1);
        assert_eq!(draft.preset_count(first), 0);
        draft.undo_presets(second);
        assert_eq!(draft.counts().replaced, 1);
        assert!(matches!(
            draft.rows[0].decisions()[2].pick,
            Pick::ManualKeep
        ));
        let copy = build(&draft, &wheels, &[]).unwrap();
        assert_eq!(
            eaclip_choice(&copy.app_overrides[0].slots[1].action),
            Some(Verb::FileMenu)
        );
    }
}

#[test]
fn pending_matches_chrome_replacements_before_and_after_setup() {
    use PresetKind::{EaClip, Native};
    let (mut wheels, _) = fixture();
    let names = [
        "搜索选中",
        "获取网址",
        "超链接md",
        "超链接两行",
        "空白页",
        "选中收藏",
        "网页收藏",
        "设置菜单",
    ];
    wheels.wheels[0].app_overrides[0].slots = names
        .into_iter()
        .map(|label| WheelSlot {
            label: label.into(),
            action: external("group", None),
            position: None,
            scene: None,
        })
        .collect();
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    let mut draft = Draft::new(&wheels, 0, chrome(), &[]).unwrap();
    let offline = |a: &ActionSpec| !chrome_links::needs_chrome_page(a);
    let native = draft.pending_presets(Native, &catalog, &scenes, offline);
    assert_eq!(
        (native.ready, native.waiting, native.connector),
        (1, 4, true)
    );
    assert_eq!(native.names, &names[1..5]);
    assert_eq!(
        draft.preselect(Native, &catalog, &scenes, offline).unwrap(),
        native.ready
    );
    let clip = draft.pending_presets(EaClip, &catalog, &scenes, |_| false);
    assert_eq!((clip.ready, clip.waiting, clip.connector), (0, 2, true));
    assert_eq!(clip.names, &names[5..7]);
    // 仅准备 EaClip 时可选中收藏。原有内置预选、手动保留和手动省去都保持原状。
    let clip = draft.pending_presets(EaClip, &catalog, &scenes, offline);
    assert_eq!((clip.ready, clip.waiting, clip.connector), (1, 1, true));
    assert_eq!(
        draft.preselect(EaClip, &catalog, &scenes, offline).unwrap(),
        1
    );
    draft.open_cells(0, &catalog).unwrap();
    draft.set_omitted(Some(1), false);
    draft.set_omitted(Some(2), true);
    let native = draft.pending_presets(Native, &catalog, &scenes, offline);
    assert_eq!((native.ready, native.waiting), (0, 2));
    draft.back();
    for (kind, expected) in [(Native, 2), (EaClip, 1)] {
        let ready = draft.pending_presets(kind, &catalog, &scenes, |_| true);
        assert_eq!(
            (ready.ready, ready.waiting, ready.connector),
            (expected, 0, false)
        );
        assert_eq!(
            draft.preselect(kind, &catalog, &scenes, |_| true).unwrap(),
            expected
        );
        assert_eq!(draft.preset_count(kind), expected + 1);
        assert_eq!(
            draft
                .pending_presets(kind, &catalog, &scenes, |_| true)
                .ready,
            0
        );
    }
    assert_eq!(draft.bulk_counts(), (1, 0));
    draft.set_omitted(None, true);
    assert_eq!(draft.bulk_counts(), (0, 1));
    let copy = build(&draft, &wheels, &[]).unwrap();
    let slots = &copy.app_overrides[0].slots;
    assert_eq!(slots.len(), 6);
    assert_eq!(slots[1].label, "获取网址");
    assert!(matches!(slots[1].action, ActionSpec::External(_)));
    assert_eq!(eaclip_choice(&slots[5].action), Some(Verb::CollectPage));
    assert!(draft
        .build(&wheels, 0, &chrome(), &[], &scenes, |a| {
            chrome_links::needs_chrome_page(a).then(|| "浏览器连接器已停用".into())
        })
        .is_err());
    draft.undo_presets(Native);
    assert_eq!(draft.preset_count(EaClip), 2);
    assert_eq!(draft.bulk_counts(), (3, 1));
    assert_eq!(
        draft
            .pending_presets(Native, &catalog, &scenes, |_| true)
            .ready,
        3
    );
}

#[test]
fn pending_excludes_wrong_layout_manual_and_omitted_groups_across_pages() {
    let (mut wheels, _) = fixture();
    let wheel = &mut wheels.wheels[0];
    wheel.slots.clear();
    for n in 0..PAGE_SIZE + 3 {
        wheel.slots.push(WheelSlot {
            label: "获取网址".into(),
            action: external(&format!("copy-{n}"), None),
            position: None,
            scene: None,
        });
    }
    for app in &mut wheel.app_overrides {
        app.slots.clone_from(&wheel.slots);
    }
    let catalog = Catalog::new(&wheels, &[]);
    let scenes = CompiledScenes::default();
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &[]).unwrap();
    let info =
        |draft: &Draft| draft.pending_presets(PresetKind::Native, &catalog, &scenes, |_| false);
    assert_eq!(info(&draft).waiting, (PAGE_SIZE + 3) * 2);
    assert_eq!(info(&draft).names, ["获取网址"]);
    draft.set_omitted(Some(0), false);
    assert!(draft.turn_page(draft.page_position(), true));
    draft.set_omitted(Some(PAGE_SIZE), true);
    assert_eq!(info(&draft).waiting, (PAGE_SIZE + 1) * 2);
    draft.set_omitted(None, true);
    assert_eq!(info(&draft).waiting, 0);
    draft.set_omitted(None, false);
    draft.open_cells(PAGE_SIZE + 1, &catalog).unwrap();
    assert_eq!(info(&draft).waiting, 2);
    draft.set_omitted(Some(0), false);
    assert_eq!(info(&draft).waiting, 1);
    draft.back();
    let expected = info(&draft).waiting;
    assert_eq!(expected, (PAGE_SIZE + 1) * 2 - 1);
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
            .unwrap(),
        expected
    );
}

#[test]
fn only_page_collection_presets_require_both_chrome_layout_and_compatible_scene() {
    let (mut wheels, _) = fixture();
    let wheel = &mut wheels.wheels[0];
    wheel.copy_layout_to_application(None, "@desktop").unwrap();
    wheel.slots[3].label = "书签菜单".into();
    for app in &mut wheel.app_overrides {
        app.slots[3].label.clone_from(&wheel.slots[3].label);
    }
    let slots = &mut wheel.app_overrides[0].slots;
    crate::wheel_workspace::position_slots(slots);
    slots[2].scene = Some("browser".into());
    slots.push(WheelSlot {
        scene: Some("editor".into()),
        ..slots[2].clone()
    });
    let scenes = |process: &str| {
        crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "browser": {"process_scope": {"allow": [process]}},
                "editor": {"process_scope": {"allow": ["code"]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap()
    };
    let allowed = scenes("chrome");
    let catalog = Catalog::new(&wheels, &[]);
    let all = ReplacementScope::All;
    let mut draft = Draft::new(&wheels, 0, all.clone(), &[]).unwrap();
    let pending = |scenes: &CompiledScenes| {
        draft.pending_presets(PresetKind::EaClip, &catalog, scenes, |_| false)
    };
    assert_eq!(pending(&allowed).waiting, 5);
    assert!(pending(&allowed).connector);
    assert_eq!(pending(&scenes("reader")).waiting, 4);
    assert!(!pending(&scenes("reader")).connector);
    assert_eq!(
        draft.eaclip_matches(&allowed),
        [(Verb::Bookmarks, 4), (Verb::CollectPage, 1)]
    );
    assert_eq!(
        draft.eaclip_matches(&scenes("reader")),
        [(Verb::Bookmarks, 4), (Verb::CollectPage, 0)]
    );
    assert_eq!(
        draft
            .preselect(PresetKind::EaClip, &catalog, &allowed, |_| true)
            .unwrap(),
        5
    );
    let preview = draft
        .build(&wheels, 0, &all, &[], &allowed, |_| None)
        .unwrap();
    for (layout, slots) in layouts(&preview) {
        assert_eq!(eaclip_choice(&slots[3].action), Some(Verb::Bookmarks));
        assert_eq!(
            eaclip_choice(&slots[2].action),
            (layout == Some("chrome.exe")).then_some(Verb::CollectPage)
        );
    }
    assert_eq!(
        preview.app_overrides[0].slots[5],
        wheels.wheels[0].app_overrides[0].slots[5]
    );
    draft.step = Step::Review;
    assert!(draft
        .build(&wheels, 0, &all, &[], &scenes("reader"), |_| None)
        .is_err());
    // 通用布局仍然允许用户手选网页收藏。
    let shared = ReplacementScope::Current(None);
    let mut manual = Draft::new(&wheels, 0, shared.clone(), &[]).unwrap();
    assert_eq!(
        manual.eaclip_matches(&allowed),
        [(Verb::Bookmarks, 1), (Verb::CollectPage, 0)]
    );
    manual.open_choices(1, &catalog).unwrap();
    manual.choose(0);
    let copy = manual
        .build(&wheels, 0, &shared, &[], &allowed, |_| None)
        .unwrap();
    assert_eq!(
        eaclip_choice(&copy.slots[2].action),
        Some(Verb::CollectPage)
    );
    // 同一候选如果被误标成预选，保存时仍要拦住。
    let Pick::Replace(choice) = &manual.rows[1].pick else {
        panic!()
    };
    manual.rows[1].pick = Pick::Preset(PresetKind::EaClip, Rc::clone(choice));
    assert!(manual
        .build(&wheels, 0, &shared, &[], &allowed, |_| None)
        .is_err());
}

#[test]
fn remaining_details_use_the_built_copy_and_refresh_after_editing() {
    let (wheels, bindings) = fixture();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft
        .open_choices(0, &Catalog::new(&wheels, &bindings))
        .unwrap();
    draft.choose(0);
    draft.set_omitted(Some(1), true);
    draft.set_omitted(Some(2), false);
    let copy = build(&draft, &wheels, &bindings).unwrap();
    draft.start_review(&copy);

    // 两格已替换、一格已省去。原来均分的第四格在副本中有明确方位。
    let inside = draft.remaining.rows(Area::Inside);
    let outside = draft.remaining.rows(Area::Outside);
    assert_eq!((inside.len(), outside.len()), (1, 8));
    assert_eq!(inside.len() + outside.len(), draft.counts().remaining());
    assert_eq!(inside[0].label, "原样保留");
    assert_eq!(inside[0].provider, "依赖 测试工具 · 已停用");
    assert_eq!(inside[0].location, "chrome.exe · 内圈 4/5");
    assert!(outside
        .iter()
        .any(|row| row.location == "通用 · 槽位 1" && row.provider == "依赖 测试工具"));
    assert!(
        outside
            .iter()
            .any(|row| row.location == "code.exe · 槽位 4"
                && row.provider == "依赖 测试工具 · 已停用")
    );

    draft.back();
    assert!(matches!(draft.step, Step::Select));
    assert!(draft.remaining.rows(Area::Inside).is_empty());
    assert!(draft.remaining.rows(Area::Outside).is_empty());
    draft.set_omitted(Some(2), true);
    let next = build(&draft, &wheels, &bindings).unwrap();
    draft.start_review(&next);
    assert!(draft.remaining.rows(Area::Inside).is_empty());
    assert_eq!(draft.remaining.rows(Area::Outside).len(), 8);
    assert_eq!(draft.remaining.first_area(), Some(Area::Outside));
    draft.open_remaining(Area::Inside);
    assert!(matches!(draft.step, Step::Review));
    assert!(draft.can_save());
}

#[test]
fn fully_filtered_copy_has_no_remaining_view() {
    let (wheels, bindings) = fixture();
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &bindings).unwrap();
    draft.set_omitted(None, true);
    let copy = build(&draft, &wheels, &bindings).unwrap();
    draft.start_review(&copy);
    assert_eq!(draft.counts().remaining(), 0);
    assert_eq!(draft.remaining.first_area(), None);
    for area in [Area::Inside, Area::Outside] {
        draft.open_remaining(area);
        assert!(matches!(draft.step, Step::Review));
    }
    assert!(draft.can_save());
}

#[test]
fn returning_from_review_restores_selection_page_instead_of_reusing_review_page() {
    let mut wheels = Wheels::default();
    wheels.wheels[0].slots = (0..=PAGE_SIZE)
        .map(|index| WheelSlot {
            label: "搜索选中".into(),
            action: external(&index.to_string(), None),
            position: Some(WheelPosition {
                ring: 0,
                sector: index as u8,
                sectors: 16,
                half_step: false,
            }),
            scene: None,
        })
        .collect();
    wheels.wheels[0].validate().unwrap();
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::All, &[]).unwrap();
    assert!(draft.turn_page(draft.page_position(), true));
    let original = draft.scroll_id();
    draft.set_omitted(Some(PAGE_SIZE), false);
    draft.set_omitted(Some(0), true);
    let preview = build(&draft, &wheels, &[]).unwrap();
    draft.start_review(&preview);
    assert_eq!(draft.page, 0);
    assert!(draft.open_remaining(Area::Inside));
    assert!(!draft.open_remaining(Area::Inside));
    draft.back();
    assert_eq!(draft.page, 0);
    assert!(!draft.can_save());
    draft.back();
    assert_eq!(draft.page, 1);
    assert_eq!(draft.scroll_id(), original);
    assert!(matches!(draft.rows[PAGE_SIZE].pick, Pick::ManualKeep));
    assert!(matches!(draft.rows[0].pick, Pick::Omit));
    assert_eq!(build(&draft, &wheels, &[]).unwrap(), preview);

    // 再从筛选首页开始，即使核对翻到末页，返回时也应回到首页。
    assert!(draft.turn_page(draft.page_position(), false));
    let list = draft.page_position();
    draft.start_review(&preview);
    assert!(!draft.turn_page(list, true));
    assert!(!draft.can_save());
    assert!(draft.turn_page(draft.page_position(), true));
    draft.back();
    assert_eq!(draft.page, 0);
}

#[test]
fn remaining_pages_cannot_save_or_skip_the_original_review_page() {
    let mut wheels = Wheels::default();
    let source = &mut wheels.wheels[0];
    source.slots = (0..PAGE_SIZE + 2)
        .map(|i| WheelSlot {
            label: format!("外部 {i}"),
            action: external(&i.to_string(), None),
            position: Some(WheelPosition {
                ring: 0,
                sector: i as u8,
                sectors: 16,
                half_step: false,
            }),
            scene: None,
        })
        .collect();
    source
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    let mut draft = Draft::new(&wheels, 0, ReplacementScope::Current(None), &[]).unwrap();
    draft.set_omitted(Some(0), true);
    draft.page = 1;
    let copy = build(&draft, &wheels, &[]).unwrap();
    draft.start_review(&copy);
    assert_eq!((draft.page, draft.pages()), (0, 2));
    assert!(!draft.can_save());
    draft.open_remaining(Area::Inside);
    draft.page = 1;
    draft.back();
    assert_eq!(draft.page, 0);
    assert!(!draft.can_save());
    draft.page = 1;
    assert!(draft.can_save());
    for (area, count) in [
        (Area::Inside, PAGE_SIZE + 1),
        (Area::Outside, PAGE_SIZE + 2),
    ] {
        assert!(draft.open_remaining(area));
        assert!(matches!(draft.step, Step::Remaining { review_page: 1, .. }));
        assert_eq!(
            (draft.page, draft.row_count(), draft.pages()),
            (0, count, 2)
        );
        assert!(draft.turn_page(draft.page_position(), true));
        assert!(!draft.open_remaining(area));
        assert_eq!(draft.page, 1);
        assert!(!draft.can_save());
        draft.set_omitted(None, true);
    }
    draft.back();
    assert!(matches!(draft.step, Step::Review));
    assert_eq!(draft.page, 1);
    assert!(draft.can_save());
    assert_eq!(build(&draft, &wheels, &[]).unwrap(), copy);
}

#[test]
fn remaining_details_separate_scene_slots_from_identical_shared_slots() {
    let (mut wheels, bindings) = fixture();
    let slots = &mut wheels.wheels[0].slots;
    crate::wheel_workspace::position_slots(slots);
    for index in [0, 3] {
        slots.push(WheelSlot {
            scene: Some("work".into()),
            ..slots[index].clone()
        });
    }
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "work": {"process_scope": {"allow": ["editor"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let scope = ReplacementScope::Current(Some(WheelScope::Scene("work".into())));
    let mut draft = Draft::new(&wheels, 0, scope.clone(), &bindings).unwrap();
    draft
        .open_choices(0, &Catalog::new(&wheels, &bindings))
        .unwrap();
    draft.choose(0);
    let copy = draft
        .build(&wheels, 0, &scope, &bindings, &scenes, |_| None)
        .unwrap();
    draft.start_review(&copy);
    let inside = draft.remaining.rows(Area::Inside);
    let outside = draft.remaining.rows(Area::Outside);
    assert_eq!((inside.len(), outside.len()), (1, 12));
    assert_eq!(inside[0].location, "通用 · 内圈 4/5 · 场景 work");
    assert!(outside
        .iter()
        .any(|row| row.label == inside[0].label && row.location == "通用 · 内圈 4/5"));
}

#[test]
fn app_only_copy_filters_the_original_layout_before_extracting_its_scene_slots() {
    let (mut wheels, bindings) = fixture();
    let wheel = &mut wheels.wheels[0];
    wheel.app_overrides.swap(0, 1);
    let package = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
        package_id: "example".into(),
        action_id: "run".into(),
        action_version: 1,
        input: serde_json::json!({}),
    });
    wheel.slots[4].action = package.clone();
    let slots = &mut wheel.app_overrides[1].slots;
    slots[4].action = package;
    crate::wheel_workspace::position_slots(slots);
    // 场景格和同方位的普通格一起替换、省去或保留，动作包仍按两格计数。
    for index in [0, 2, 3, 4] {
        slots.push(WheelSlot {
            scene: Some("web".into()),
            ..slots[index].clone()
        });
    }
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "web": {"process_scope": {"allow": ["chrome"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let original = wheels.clone();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft.set_app_only(true, &wheels, &bindings).unwrap();
    draft
        .open_choices(0, &Catalog::new(&wheels, &bindings))
        .unwrap();
    draft.choose(0);
    draft.set_omitted(Some(1), true);
    draft.set_omitted(Some(2), false);
    assert!(draft.app_only);
    assert_eq!(draft.other_external_count(), 8);
    assert_eq!(draft.package_count(), 2);
    assert_eq!(
        draft.counts(),
        Counts {
            kept: 2,
            omitted: 2,
            replaced: 3,
            outside: 0
        }
    );

    let copy = draft
        .build(&wheels, 0, &chrome(), &bindings, &scenes, |_| None)
        .unwrap();
    let mut expected = original.wheels[0].app_overrides[1].clone();
    for index in [0, 1, 5] {
        expected.slots[index].action = ActionSpec::ShowSearch;
    }
    expected.slots.remove(6);
    expected.slots.remove(2);
    assert_ne!(copy.id, original.wheels[0].id);
    assert_eq!(copy.slots, Wheels::default().wheels[0].slots);
    assert_eq!(copy.app_overrides, [expected]);
    draft.start_review(&copy);
    let inside = draft.remaining.rows(Area::Inside);
    assert_eq!(inside.len(), draft.counts().remaining());
    assert_eq!(inside[0].location, "chrome.exe · 内圈 4/5");
    assert_eq!(inside[1].location, "chrome.exe · 内圈 4/5 · 场景 web");
    assert!(draft.remaining.rows(Area::Outside).is_empty());
    assert_eq!(wheels, original);
}

#[test]
fn toggling_app_only_preserves_per_cell_choices_and_restores_outside_layouts() {
    let (wheels, bindings) = fixture();
    let catalog = Catalog::new(&wheels, &bindings);
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    draft.open_cells(0, &catalog).unwrap();
    draft.open_choices(0, &catalog).unwrap();
    draft.choose(0);
    draft.set_omitted(Some(1), true);
    draft.back();
    let full = build(&draft, &wheels, &bindings).unwrap();
    draft.set_app_only(true, &wheels, &bindings).unwrap();
    let compact = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(compact.app_overrides, full.app_overrides[..1]);
    draft.set_app_only(false, &wheels, &bindings).unwrap();
    assert!(!draft.app_only);
    assert_eq!(draft.counts().outside, 8);
    assert_eq!(build(&draft, &wheels, &bindings).unwrap(), full);
}

#[test]
fn extracting_only_an_application_can_keep_every_matching_slot() {
    let (wheels, bindings) = fixture();
    let mut draft = Draft::new(&wheels, 0, chrome(), &bindings).unwrap();
    assert!(build(&draft, &wheels, &bindings).is_err());
    draft.set_app_only(true, &wheels, &bindings).unwrap();
    let copy = build(&draft, &wheels, &bindings).unwrap();
    assert_eq!(copy.app_overrides, wheels.wheels[0].app_overrides[..1]);
    assert_eq!(copy.slots, Wheels::default().wheels[0].slots);
    draft.start_review(&copy);
    assert!(draft.set_app_only(false, &wheels, &bindings).is_err());
    draft.back();
    draft.set_app_only(false, &wheels, &bindings).unwrap();
    assert!(build(&draft, &wheels, &bindings).is_err());
}

#[test]
fn app_only_requires_a_whole_application_scope() {
    let (mut wheels, bindings) = fixture();
    let slots = &mut wheels.wheels[0].app_overrides[0].slots;
    crate::wheel_workspace::position_slots(slots);
    slots[0].scene = Some("web".into());
    let scene = WheelScope::AppScene {
        process: "chrome.exe".into(),
        name: "web".into(),
    };
    for scope in [
        ReplacementScope::All,
        ReplacementScope::Current(None),
        ReplacementScope::Current(Some(scene)),
    ] {
        let mut draft = Draft::new(&wheels, 0, scope, &bindings).unwrap();
        assert!(draft.set_app_only(true, &wheels, &bindings).is_err());
        assert!(!draft.app_only);
    }
}
