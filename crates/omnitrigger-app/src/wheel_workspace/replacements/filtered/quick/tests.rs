use super::super::super::tests::external;
use super::*;
use crate::wheels::WheelPosition;

fn fixture(count: usize) -> Wheels {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    wheel.app_overrides[0].slots = (0..count)
        .map(|i| WheelSlot {
            label: "搜索选中".into(),
            action: external("a", None),
            position: Some(WheelPosition {
                ring: (i / 16) as u8,
                sector: (i % 16) as u8,
                sectors: 16,
                half_step: false,
            }),
            scene: None,
        })
        .collect();
    wheels
}

fn quick(wheels: &Wheels, bindings: &[Binding]) -> Draft {
    let scope = ReplacementScope::Current(Some(WheelScope::App("Chrome.EXE".into())));
    let mut draft = Draft::new(wheels, 0, scope, bindings).unwrap();
    Rc::make_mut(&mut draft.quick).visible = true;
    draft
}

fn decide(draft: &mut Draft, catalog: &Catalog<'_>, index: usize, decision: Decision) {
    let shown = draft.quick.clone();
    let places = draft.quick_places();
    let place = places[draft.quick_page(places.len()) * PER_PAGE + index];
    draft
        .quick_decide(&shown, index, place, decision, catalog)
        .unwrap();
}

#[test]
fn interleaved_calls_target_the_exact_scene_slot_and_recheck_the_binding() {
    let mut wheels = fixture(3);
    let slots = &mut wheels.wheels[0].app_overrides[0].slots;
    slots[0].label = "查询".into();
    slots[1].action = external("b", None);
    slots[2] = WheelSlot {
        scene: Some("work".into()),
        ..slots[0].clone()
    };
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({"work":{"process_scope":{"allow":["chrome"]}}}))
            .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    let mut binding = crate::settings::defaults().remove(0);
    binding.message = "查询".into();
    binding.action = ActionSpec::ShowSearch;
    let mut bindings = [binding];
    let catalog = Catalog::new(&wheels, &bindings).for_filter(SearchSite::default());
    let mut draft = quick(&wheels, &bindings);
    let places = draft.quick_places();
    assert_eq!(
        places
            .iter()
            .map(|p| (p.parent, p.offset, p.cell.slot))
            .collect::<Vec<_>>(),
        [(0, 0, 0), (1, 0, 1), (0, 1, 2)]
    );
    assert!(matches!(draft.rows[0].pick, Pick::Keep));
    decide(&mut draft, &catalog, 1, Decision::Replace);
    assert!(matches!(
        draft.step,
        Step::Candidates {
            parent: None,
            index: 1,
            ..
        }
    ));
    draft.choose(0);
    assert!(draft.quick_active());
    assert!(matches!(
        draft.decision_at(places[1]),
        Some(Pick::Replace(_))
    ));
    decide(&mut draft, &catalog, 1, Decision::Omit);
    decide(&mut draft, &catalog, 2, Decision::Replace);
    let Step::Candidates {
        parent: Some(0),
        index: 1,
        choices,
        ..
    } = &draft.step
    else {
        panic!()
    };
    assert_eq!(choices.len(), 1);
    assert!(choices[0].from_binding);
    let shown = choices.clone();
    draft.back();
    assert!(draft.quick_active());
    assert!(matches!(draft.rows[0].pick, Pick::Keep));
    decide(&mut draft, &catalog, 2, Decision::Replace);
    let Step::Candidates { choices, .. } = &draft.step else {
        panic!()
    };
    assert!(!Rc::ptr_eq(&shown, choices));
    draft.choose(0);
    assert!(draft.quick_active());
    let build =
        |bindings: &[Binding]| draft.build(&wheels, 0, &draft.scope, bindings, &scenes, |_| None);
    let copy = build(&bindings).unwrap();
    let mut expected = wheels.wheels[0].app_overrides[0].slots.clone();
    expected[2].action = ActionSpec::ShowSearch;
    expected.remove(1);
    assert_eq!(copy.app_overrides[0].slots, expected);
    bindings[0].spec.id += 1;
    assert!(build(&bindings).is_err());
}

#[test]
fn manual_choices_survive_bulk_undo_and_search_site_changes() {
    let wheels = fixture(5);
    let mut draft = quick(&wheels, &[]);
    let scenes = CompiledScenes::default();
    let catalog = Catalog::new(&wheels, &[]).for_filter(SearchSite::Google);
    draft
        .preselect(PresetKind::Native, &catalog, &scenes, |_| true)
        .unwrap();
    decide(&mut draft, &catalog, 0, Decision::Keep);
    decide(&mut draft, &catalog, 1, Decision::Omit);
    decide(&mut draft, &catalog, 2, Decision::Replace);
    draft.choose(0);
    draft.undo_presets(PresetKind::Native);
    assert_eq!(draft.bulk_counts(), (2, 0));
    draft.set_omitted(None, true);
    decide(&mut draft, &catalog, 3, Decision::Omit);
    assert_eq!(draft.bulk_counts(), (0, 1));
    draft.set_omitted(None, false);
    draft
        .set_search_site(SearchSite::GoogleHk, &wheels, &[])
        .unwrap();
    let hk = Catalog::new(&wheels, &[]).for_filter(draft.search_site);
    assert_eq!(
        draft
            .preselect(PresetKind::Native, &hk, &scenes, |_| true)
            .unwrap(),
        1
    );
    let parts = draft.rows[0].decisions();
    assert!(matches!(parts[0].pick, Pick::ManualKeep));
    assert!(matches!(parts[1].pick, Pick::Omit));
    assert!(matches!(parts[2].pick, Pick::Replace(_)));
    assert!(matches!(parts[3].pick, Pick::Omit));
    let copy = draft
        .build(&wheels, 0, &draft.scope, &[], &scenes, |_| None)
        .unwrap();
    let slots = &copy.app_overrides[0].slots;
    assert_eq!(slots.len(), 3);
    assert_eq!(slots[0], wheels.wheels[0].app_overrides[0].slots[0]);
    assert_eq!(
        slots[1].action,
        ActionSpec::Selection(SearchSite::Google.action())
    );
    assert_eq!(
        slots[2].action,
        ActionSpec::Selection(SearchSite::GoogleHk.action())
    );
}

#[test]
fn pending_pages_clamp_and_reject_stale_clicks_across_review() {
    let wheels = fixture(2 * PER_PAGE + 1);
    let catalog = Catalog::new(&wheels, &[]).for_filter(SearchSite::default());
    let mut draft = quick(&wheels, &[]);
    let view = Rc::make_mut(&mut draft.quick);
    view.pending = true;
    view.page = 2;
    let shown = draft.quick.clone();
    let last = *draft.quick_places().last().unwrap();
    assert_eq!(draft.pages(), 1);
    decide(&mut draft, &catalog, 0, Decision::Keep);
    assert_eq!(draft.quick_page(draft.quick_places().len()), 1);
    assert!(matches!(draft.decision_at(last), Some(Pick::ManualKeep)));
    let now = draft.quick.clone();
    let here = draft.quick_places()[PER_PAGE];
    assert!(draft
        .quick_decide(&shown, 0, here, Decision::Omit, &catalog)
        .is_err());
    assert!(draft
        .quick_decide(&now, 0, last, Decision::Omit, &catalog)
        .is_err());
    assert!(draft
        .quick_decide(&now, PER_PAGE, here, Decision::Omit, &catalog)
        .is_err());
    decide(&mut draft, &catalog, 0, Decision::Omit);
    assert_eq!(draft.quick.page, 1);
    assert_eq!(draft.page, 0);
    let copy = draft
        .build(
            &wheels,
            0,
            &draft.scope,
            &[],
            &CompiledScenes::default(),
            |_| None,
        )
        .unwrap();
    draft.start_review(&copy);
    assert!(!draft.quick_active() && !draft.can_save());
    assert!(draft.turn_page(draft.page_position(), true));
    assert!(draft.can_save());
    assert!(draft.open_remaining(Area::Inside));
    assert!(!draft.can_save());
    draft.back();
    assert_eq!(draft.page, 1);
    draft.back();
    assert!(draft.quick_active() && draft.quick.pending);
    assert_eq!((draft.page, draft.quick.page), (0, 1));
    assert_eq!(draft.quick_places().len(), 2 * PER_PAGE - 1);
    assert!(matches!(draft.decision_at(here), Some(Pick::Omit)));
}

#[test]
fn browsing_candidates_restores_grouped_presets_but_not_an_existing_split() {
    let wheels = fixture(3);
    let catalog = Catalog::new(&wheels, &[]).for_filter(SearchSite::default());
    let mut draft = quick(&wheels, &[]);
    draft
        .preselect(
            PresetKind::Native,
            &catalog,
            &CompiledScenes::default(),
            |_| true,
        )
        .unwrap();
    let before = draft.rows[0].pick.replacement().unwrap().clone();
    decide(&mut draft, &catalog, 1, Decision::Replace);
    draft.back();
    assert_eq!(draft.rows[0].pick.replacement(), Some(&before));
    assert!(draft.rows[0].pick.is_preset());
    assert_eq!(draft.rows[0].decisions().len(), 1);
    decide(&mut draft, &catalog, 1, Decision::Omit);
    decide(&mut draft, &catalog, 0, Decision::Replace);
    draft.back();
    assert_eq!(draft.rows[0].decisions().len(), 3);
    assert!(matches!(draft.rows[0].decisions()[1].pick, Pick::Omit));
    assert_eq!(draft.search_preset_count(), 2);
}

#[test]
fn bulk_actions_invalidate_the_previous_view_even_when_the_cell_does_not_move() {
    let wheels = fixture(3);
    let catalog = Catalog::new(&wheels, &[]).for_filter(SearchSite::default());
    let mut draft = quick(&wheels, &[]);
    let stale = draft.quick.clone();
    let first = draft.quick_places()[0];
    draft.set_omitted(None, true);
    assert!(draft
        .quick_decide(&stale, 0, first, Decision::Keep, &catalog)
        .is_err());
    assert_eq!(draft.bulk_counts(), (0, 3));
    draft.set_omitted(None, false);
    let stale = draft.quick.clone();
    draft
        .preselect(
            PresetKind::Native,
            &catalog,
            &CompiledScenes::default(),
            |_| true,
        )
        .unwrap();
    assert!(draft
        .quick_decide(&stale, 0, first, Decision::Omit, &catalog)
        .is_err());
    assert_eq!(draft.search_preset_count(), 3);
}

#[test]
fn grouped_alias_does_not_leak_to_a_sibling() {
    let mut wheels = fixture(2);
    wheels.wheels[0].app_overrides[0].slots[1].label = "另一个名字".into();
    let catalog = Catalog::new(&wheels, &[]).for_filter(SearchSite::default());
    let mut draft = quick(&wheels, &[]);
    Rc::make_mut(&mut draft.quick).visible = false;
    draft.open_choices(0, &catalog).unwrap();
    draft.choose(0);
    Rc::make_mut(&mut draft.quick).visible = true;
    let shown = draft.quick.clone();
    let sibling = draft.quick_places()[1];
    assert!(draft
        .quick_decide(&shown, 1, sibling, Decision::Keep, &catalog)
        .unwrap_err()
        .contains("查看原轮盘"));
    assert!(matches!(draft.rows[0].pick, Pick::Replace(_)));
    assert_eq!(draft.counts().replaced, 2);
}

#[test]
fn quick_decisions_require_a_whole_application_scope() {
    let mut wheels = fixture(2);
    wheels.wheels[0].slots[0].action = external("other", None);
    wheels.wheels[0].app_overrides[0].slots[1].scene = Some("work".into());
    let catalog = Catalog::new(&wheels, &[]);
    for scope in [
        ReplacementScope::All,
        ReplacementScope::Current(None),
        ReplacementScope::Current(Some(WheelScope::AppScene {
            process: "Chrome.EXE".into(),
            name: "work".into(),
        })),
    ] {
        let mut draft = Draft::new(&wheels, 0, scope, &[]).unwrap();
        Rc::make_mut(&mut draft.quick).visible = true;
        assert!(!draft.quick_active());
        let shown = draft.quick.clone();
        let place = draft.quick_places()[0];
        assert!(draft
            .quick_decide(&shown, 0, place, Decision::Omit, &catalog)
            .is_err());
        assert_eq!(draft.counts().omitted, 0);
    }
}
