use super::*;

fn middle(id: u64, shape: GestureShape) -> TriggerSpec {
    spec(
        id,
        &[],
        Activation::Gesture {
            button: MIDDLE,
            shape,
        },
    )
}

fn draw(engine: &mut Engine, points: &[(i32, i32)], at: u64) -> Vec<u64> {
    engine.pointer_moved(points[0], at);
    assert!(input(engine, InputKind::Down(MIDDLE), at).consume);
    for &point in &points[1..] {
        assert_eq!(engine.pointer_moved(point, at + 1), Decision::default());
    }
    let up = input(engine, InputKind::Up(MIDDLE), at + 2);
    assert!(up.consume && up.replay.is_empty());
    up.triggered
}

#[test]
fn a_miss_keeps_the_press_candidates_and_normalized_shape_only_once() {
    let mut before = middle(17, shape(&[Left]));
    before.pointer_scope.allow.push("reader".into());
    let mut after = middle(19, shape(&[Right]));
    after.pointer_scope.allow.push("editor".into());
    let mut engine = Engine::new(vec![
        before,
        after,
        gesture(21, &[Right]),
        middle(23, shape(&[Down])),
    ])
    .unwrap();
    engine
        .set_pointer_context(Some("reader"), WindowRole::Application)
        .unwrap();
    engine.pointer_moved((-250, 120), 0);
    assert!(input(&mut engine, InputKind::Down(MIDDLE), 1).consume);
    engine.pointer_moved((-150, 120), 2);
    engine
        .set_pointer_context(Some("editor"), WindowRole::Application)
        .unwrap();
    assert!(engine.take_gesture_miss().is_none());
    let up = input(&mut engine, InputKind::Up(MIDDLE), 3);
    assert!(up.consume && up.triggered.is_empty() && up.replay.is_empty());
    let miss = engine.take_gesture_miss().unwrap();
    assert!(engine.take_gesture_miss().is_none());
    assert_eq!(
        miss.shape(),
        GestureShape::from_polyline(&[(0, 0), (100, 0)]).unwrap()
    );
    assert_eq!(miss.ending(), GestureEnding::Normal);
    assert_eq!(format!("{miss:?}"), "GestureMiss { .. }");
    engine
        .replace_bindings(vec![middle(42, shape(&[Up]))])
        .unwrap();
    assert_eq!(miss.candidates().collect::<Vec<_>>(), [17, 23]);
}

#[test]
fn a_hook_is_preserved_but_direct_and_corrected_hits_are_not_misses() {
    let mut engine = v_engine(MIDDLE, &[]);
    let hook = [(0, 0), (10, 20), (20, 0), (20, 2), (22, 2), (22, 4)];
    assert!(draw(&mut engine, &hook, 0).is_empty());
    let miss = engine.take_gesture_miss().unwrap();
    assert_eq!(miss.ending(), GestureEnding::Hook);
    assert_eq!(miss.candidates().collect::<Vec<_>>(), [1]);
    assert_eq!(draw(&mut engine, &hook[..3], 10), [1]);
    assert!(engine.take_gesture_miss().is_none());
    let retrace = [(0, 0), (8, 14), (16, 0), (16, 4)];
    assert_eq!(draw(&mut engine, &retrace, 20), [1]);
    assert!(engine.take_gesture_miss().is_none());
}

#[test]
fn unclaimed_short_interrupted_and_injected_strokes_do_not_report_misses() {
    let mut engine = v_engine(MIDDLE, &[]);
    engine.pointer_moved((0, 0), 0);
    input(&mut engine, InputKind::Down(MIDDLE), 0);
    assert_eq!(input(&mut engine, InputKind::Up(MIDDLE), 1).replay.len(), 2);
    assert!(engine.take_gesture_miss().is_none());
    assert!(draw(&mut engine, &[(0, 0), (15, 0)], 10).is_empty());
    assert!(engine.take_gesture_miss().is_none());
    begin_v(&mut engine, MIDDLE, 20);
    let injected = InputEvent {
        kind: InputKind::Up(MIDDLE),
        injected: true,
    };
    assert_eq!(engine.process_at(injected, 22), Decision::default());
    assert!(engine.take_gesture_miss().is_none());
    engine.cancel();
    assert!(input(&mut engine, InputKind::Up(MIDDLE), 23).consume);
    assert!(engine.take_gesture_miss().is_none());

    begin_v(&mut engine, MIDDLE, 30);
    input(&mut engine, InputKind::Down(CAPS), 32);
    assert!(input(&mut engine, InputKind::Up(MIDDLE), 33).consume);
    assert!(engine.take_gesture_miss().is_none());
}

#[test]
fn other_buttons_prefixes_and_close_choices_are_not_middle_misses() {
    let mut other = v_engine(RIGHT, &[]);
    begin_v(&mut other, RIGHT, 0);
    assert!(
        input(&mut other, InputKind::Up(RIGHT), 2)
            .triggered
            .is_empty()
    );
    assert!(other.take_gesture_miss().is_none());

    let mut prefixed = v_engine(MIDDLE, &[CAPS]);
    assert!(input(&mut prefixed, InputKind::Down(CAPS), 0).consume);
    assert!(draw(&mut prefixed, &[(0, 0), (100, 0)], 1).is_empty());
    assert!(prefixed.take_gesture_miss().is_none());

    let mut tied = Engine::new(vec![
        middle(1, shape(&[Right])),
        middle(2, shape(&[DownRight])),
    ])
    .unwrap();
    assert!(draw(&mut tied, &[(0, 0), (200, 96)], 0).is_empty());
    assert!(tied.take_gesture_choice().is_some());
    assert!(tied.take_gesture_miss().is_none());
}

#[test]
fn blocked_gestures_are_neither_misses_nor_available_candidates() {
    let mut unavailable = middle(9, shape(&[Right]));
    unavailable.process_scope.allow.push("chrome".into());
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(
            vec![middle(1, shape(&[Right])), middle(2, shape(&[Left]))],
            ExcludedApplications::default(),
            FallbackPolicy {
                unavailable: vec![unavailable],
                protected: [1, 2].into(),
            },
        )
        .unwrap();
    engine.set_foreground_process(Some("chrome")).unwrap();
    assert!(draw(&mut engine, &[(0, 0), (100, 0)], 0).is_empty());
    assert!(engine.take_gesture_miss().is_none());
    assert!(draw(&mut engine, &[(0, 0), (0, 100)], 10).is_empty());
    let miss = engine.take_gesture_miss().unwrap();
    assert_eq!(miss.candidates().collect::<Vec<_>>(), [2]);
}

#[test]
fn a_blocked_retry_is_not_a_miss() {
    let points = [(0, 0), (8, 14), (16, 0), (16, 4)];
    let mut blocked = middle(9, GestureShape::from_polyline(&points).unwrap());
    blocked.process_scope.allow.push("chrome".into());
    let v = GestureShape::from_polyline(&[(0, 0), (50, 100), (100, 0)]).unwrap();
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(
            vec![middle(1, v)],
            ExcludedApplications::default(),
            FallbackPolicy {
                unavailable: vec![blocked],
                protected: [1].into(),
            },
        )
        .unwrap();
    engine.set_foreground_process(Some("chrome")).unwrap();
    assert!(draw(&mut engine, &points, 0).is_empty());
    assert!(engine.take_gesture_miss().is_none());
    engine.set_foreground_process(Some("editor")).unwrap();
    assert_eq!(draw(&mut engine, &points, 10), [1]);
    assert!(engine.take_gesture_miss().is_none());
}

#[test]
fn the_next_input_or_reconfiguration_discards_an_unread_miss() {
    let mut engine = v_engine(MIDDLE, &[]);
    let points = [(0, 0), (100, 0)];
    assert!(draw(&mut engine, &points, 0).is_empty());
    assert_eq!(
        input(&mut engine, InputKind::Up(MIDDLE), 3),
        Decision::default()
    );
    assert!(engine.take_gesture_miss().is_none());
    assert!(draw(&mut engine, &points, 10).is_empty());
    engine
        .replace_bindings(vec![middle(42, shape(&[Left]))])
        .unwrap();
    assert!(engine.take_gesture_miss().is_none());
    assert!(draw(&mut engine, &points, 20).is_empty());
    assert_eq!(
        engine
            .take_gesture_miss()
            .unwrap()
            .candidates()
            .collect::<Vec<_>>(),
        [42]
    );
}
