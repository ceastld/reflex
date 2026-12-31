//! 从试画到确认和撤销，所有记录都留在独立临时目录。
use super::*;
use std::fs;

fn fixture(dir: &tempfile::TempDir) -> (std::path::PathBuf, Vec<Binding>) {
    let config = dir.path().join("bindings.json");
    let gesture = |id: u64, direction: &str, enabled: bool| {
        json!({
            "id":id, "enabled":enabled, "message":"浏览器复制",
            "scene":"web", "pointer_scope":{"allow":["@browsers"]},
            "held":[{"kind":"key","value":20}],
            "activation":{"kind":"gesture","value":{"button":{"kind":"middle"},"path":[direction]}},
            "action":{"kind":"send_shortcut","keys":[162,67],"timing":{"key_down_delay_ms":15}}
        })
    };
    let document = json!({
        "version":25, "app_sets":{"browsers":["chrome","msedge"]},
        "scenes":{"web":{"process_scope":{"allow":["@browsers"]}}},
        "bindings":[gesture(7, "up", true), gesture(8, "down", true), gesture(9, "left", false),
            {"id":10,"enabled":true,"message":"普通按键","held":[],
             "activation":{"kind":"press","value":{"kind":"key","value":116}},
             "action":{"kind":"notification"}}]
    });
    fs::write(&config, document.to_string()).unwrap();
    let live = settings::load_from(&config).unwrap();
    (config, live)
}

#[test]
fn replacing_a_stroke_preserves_the_entire_binding_and_supports_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (config, live) = fixture(&dir);
    let original = fs::read(&config).unwrap();
    let drawn = GestureShape::from_polyline(&[(0, 0), (38, 90), (100, 4)]).unwrap();
    let request = replacement(&config, &live, 7, drawn).unwrap();
    let preview = reflex::stage(&config, request.clone(), true).unwrap();
    assert_eq!(preview.ids, [7]);
    assert!(reflex::stage(&config, request, true).is_err());
    assert_eq!(fs::read(&config).unwrap(), original);

    let mut expected = live.clone();
    let Activation::Gesture { shape, .. } = &mut expected[0].spec.activation else {
        panic!("夹具应为手势");
    };
    *shape = drawn;
    assert!(settings::same_bindings(&expected, &preview.next));
    assert!(preview.commit(&config, &live).unwrap().is_none());
    let saved = settings::load_from(&config).unwrap();
    assert!(settings::same_bindings(&expected, &saved));
    let undo = reflex::pending(&config, true).unwrap().unwrap();
    assert!(undo.commit(&config, &saved).unwrap().is_none());
    assert!(settings::same_bindings(
        &live,
        &settings::load_from(&config).unwrap()
    ));
}

#[test]
fn disabled_non_gesture_duplicate_and_stale_changes_leave_no_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let (config, live) = fixture(&dir);
    let drawn = GestureShape::from_polyline(&[(0, 0), (100, 0)]).unwrap();
    for id in [9, 10] {
        assert!(replacement(&config, &live, id, drawn).is_err());
    }
    assert!(replacement(&config, &live, 7, shape(&live[0]).unwrap()).is_err());
    let duplicate = replacement(&config, &live, 7, shape(&live[1]).unwrap()).unwrap();
    let error = reflex::stage(&config, duplicate, true).unwrap_err();
    assert!(error.conflict.is_some());

    let stale = replacement(&config, &live, 7, drawn).unwrap();
    let changed = fs::read_to_string(&config)
        .unwrap()
        .replace("普通按键", "其他按键");
    fs::write(&config, &changed).unwrap();
    assert!(replacement(&config, &live, 7, drawn).is_err());
    assert!(reflex::stage(&config, stale, true).is_err());
    assert!(!reflex::has_pending(&config).unwrap());
    assert_eq!(fs::read_to_string(config).unwrap(), changed);
}

#[test]
fn sharp_and_round_variants_can_be_saved_separately_even_when_their_points_are_close() {
    let dir = tempfile::tempdir().unwrap();
    let (config, live) = fixture(&dir);
    let sharp = GestureShape::from_polyline(&[(0, 0), (30, 100), (60, 0)]).unwrap();
    let round = GestureShape::from_polyline(&[
        (0, 0),
        (2, 38),
        (6, 71),
        (12, 92),
        (20, 100),
        (28, 92),
        (34, 71),
        (38, 38),
        (40, 0),
    ])
    .unwrap();
    assert!(sharp.similarity(&round) >= omnitrigger_core::GESTURE_DUPLICATE);
    let request = replacement(&config, &live, 7, sharp).unwrap();
    let first = reflex::stage(&config, request, true).unwrap();
    assert!(first.commit(&config, &live).unwrap().is_none());
    let current = settings::load_from(&config).unwrap();
    let request = additional(&config, &current, 7, round).unwrap();
    let draft = reflex::stage(&config, request, true).unwrap();
    assert!(draft.commit(&config, &current).unwrap().is_none());
    let saved = settings::load_from(&config).unwrap();
    assert_eq!(shape(&saved[0]), Some(sharp));
    assert_eq!(shape(saved.last().unwrap()), Some(round));
}

#[test]
fn adding_a_stroke_keeps_the_original_and_undo_removes_only_the_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (config, live) = fixture(&dir);
    let drawn = GestureShape::from_polyline(&[(0, 0), (100, 0)]).unwrap();
    let request = additional(&config, &live, 7, drawn).unwrap();
    assert!(request.base.is_some() && request.changes[0].get("id").is_none());
    let preview = reflex::stage(&config, request, true).unwrap();
    assert_eq!(preview.ids, [11]);
    assert!(settings::same_bindings(
        &live,
        &settings::load_from(&config).unwrap()
    ));

    // 除编号与形状外，前缀、鼠标键、场景和应用集合引用、快捷键时序均须保留。
    let mut expected = live.clone();
    let mut copy = live[0].clone();
    copy.spec.id = 11;
    let Activation::Gesture { shape, .. } = &mut copy.spec.activation else {
        panic!("夹具应为手势");
    };
    *shape = drawn;
    expected.push(copy);
    assert!(settings::same_bindings(&expected, &preview.next));
    assert!(preview.commit(&config, &live).unwrap().is_none());
    let saved = settings::load_from(&config).unwrap();
    assert!(settings::same_bindings(&expected, &saved));
    let undo = reflex::pending(&config, true).unwrap().unwrap();
    assert_eq!(undo.ids, [11]);
    assert!(undo.commit(&config, &saved).unwrap().is_none());
    assert!(settings::same_bindings(
        &live,
        &settings::load_from(&config).unwrap()
    ));
}

#[test]
fn additional_strokes_reject_near_duplicates_conflicts_and_stale_sources() {
    let dir = tempfile::tempdir().unwrap();
    let (config, live) = fixture(&dir);
    let old = shape(&live[0]).unwrap();
    let near = GestureShape::from_polyline(&[(0, 100), (4, 0)]).unwrap();
    assert_ne!(old, near);
    assert!(old.similarity(&near) >= omnitrigger_core::GESTURE_DUPLICATE);
    for drawn in [old, near] {
        assert!(additional(&config, &live, 7, drawn).is_err());
    }
    for other in &live[1..=2] {
        let request = additional(&config, &live, 7, shape(other).unwrap()).unwrap();
        let error = reflex::stage(&config, request, true).unwrap_err();
        assert_eq!(error.conflict, Some([other.spec.id, 11]));
    }
    let drawn = GestureShape::from_polyline(&[(0, 0), (100, 0)]).unwrap();
    for id in [9, 10] {
        assert!(additional(&config, &live, id, drawn).is_err());
    }
    let stale = additional(&config, &live, 7, drawn).unwrap();
    let changed = fs::read_to_string(&config)
        .unwrap()
        .replace("浏览器复制", "新提示");
    fs::write(&config, &changed).unwrap();
    assert!(additional(&config, &live, 7, drawn).is_err());
    assert!(reflex::stage(&config, stale, true).is_err());
    assert!(!reflex::has_pending(&config).unwrap());
    assert_eq!(fs::read_to_string(config).unwrap(), changed);
}
