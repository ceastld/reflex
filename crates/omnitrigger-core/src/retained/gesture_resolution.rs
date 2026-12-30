//! 同一窗口首次补全进程信息与真实切窗的按压、释放序列。
use crate::{
    Activation, Button, Decision, Engine, FallbackPolicy, GestureDirection, GestureShape,
    InputEvent, InputKind, MouseButton, PointerRegion, ScreenRect, TriggerCondition, TriggerSpec,
    WindowRole,
};

const MIDDLE: Button = Button::Mouse(MouseButton::Middle);

fn gesture(id: u64, direction: GestureDirection) -> TriggerSpec {
    TriggerSpec {
        id,
        activation: Activation::Gesture {
            button: MIDDLE,
            shape: GestureShape::from_directions(&[direction]).unwrap(),
        },
        held: vec![],
        keyboard: Default::default(),
        wheel: Default::default(),
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: Default::default(),
    }
}

fn input(engine: &mut Engine, kind: InputKind, ms: u64) -> Decision {
    engine.process_at(
        InputEvent {
            kind,
            injected: false,
        },
        ms,
    )
}

fn swipe(engine: &mut Engine, dx: i32) {
    engine.pointer_moved((100, 100), 0);
    let down = input(engine, InputKind::Down(MIDDLE), 1);
    assert!(down.consume && down.replay.is_empty() && down.triggered.is_empty());
    assert_eq!(
        engine.pointer_moved((100 + dx, 100), 10),
        Decision::default()
    );
    assert_eq!(
        engine.gesture_session(),
        Some((MIDDLE, dx.unsigned_abs() >= crate::GESTURE_START_PX))
    );
}

fn resolve(engine: &mut Engine) {
    assert_eq!(
        engine
            .resolve_foreground_context(Some("Chrome.exe"), WindowRole::Application)
            .unwrap(),
        Decision::default()
    );
}

fn release(engine: &mut Engine, hits: &[u64]) {
    let up = input(engine, InputKind::Up(MIDDLE), 20);
    assert!(up.consume && up.replay.is_empty());
    assert_eq!(up.triggered, hits);
    assert!(engine.gesture_session().is_none() && engine.take_gesture_choice().is_none());
    assert_eq!(
        input(engine, InputKind::Up(MIDDLE), 21),
        Decision::default()
    );
}

#[test]
fn first_resolution_preserves_the_original_global_stroke_and_only_one_release() {
    let right = gesture(1, GestureDirection::Right);
    let mut key = right.clone();
    key.id = 4;
    key.activation = Activation::Press(Button::Key(0x75));
    key.process_scope.allow.push("chrome".into());
    let mut engine = Engine::new(vec![
        right,
        gesture(2, GestureDirection::Left),
        gesture(3, GestureDirection::Down),
        key,
    ])
    .unwrap();
    assert!(engine.needs_process_context());
    engine.set_foreground_process(Some("notepad")).unwrap();
    engine.switch_foreground();
    swipe(&mut engine, 60);
    assert!(
        engine
            .resolve_foreground_context(Some("bad/name"), WindowRole::Application)
            .is_err()
    );
    resolve(&mut engine);
    assert_eq!(engine.foreground_process(), Some("chrome"));
    assert_eq!(engine.gesture_origin(), Some((100, 100)));
    assert_eq!(engine.gesture_session(), Some((MIDDLE, true)));
    assert!(input(&mut engine, InputKind::Down(MIDDLE), 12).consume);
    engine.pointer_moved((220, 100), 19);
    release(&mut engine, &[1]);
}

#[test]
fn actual_switches_and_known_context_changes_still_cancel() {
    let new = || Engine::new(vec![gesture(1, GestureDirection::Right)]).unwrap();
    let mut engine = new();
    swipe(&mut engine, 60);
    engine.switch_foreground();
    resolve(&mut engine);
    release(&mut engine, &[]);

    let mut engine = new();
    engine.set_foreground_process(Some("notepad")).unwrap();
    swipe(&mut engine, 60);
    resolve(&mut engine);
    release(&mut engine, &[]);

    let mut engine = new();
    swipe(&mut engine, 4);
    engine.switch_foreground();
    resolve(&mut engine);
    engine.pointer_moved((220, 100), 19);
    release(&mut engine, &[]);
}

#[test]
fn resolving_before_the_first_stroke_keeps_the_original_origin_and_click() {
    let new = || Engine::new(vec![gesture(1, GestureDirection::Right)]).unwrap();
    let mut engine = new();
    swipe(&mut engine, 4);
    assert!(
        engine
            .resolve_foreground_context(Some("bad/name"), WindowRole::Application)
            .is_err()
    );
    resolve(&mut engine);
    assert_eq!(engine.gesture_session(), Some((MIDDLE, false)));
    assert_eq!(engine.gesture_origin(), Some((100, 100)));
    // 从已经划过的 4 px 继续，若丢失原始起点就无法达到 32 px。
    engine.pointer_moved((132, 100), 19);
    release(&mut engine, &[1]);

    let mut engine = new();
    swipe(&mut engine, 0);
    resolve(&mut engine);
    resolve(&mut engine);
    let up = input(&mut engine, InputKind::Up(MIDDLE), 20);
    assert!(up.consume && up.triggered.is_empty());
    assert_eq!(up.replay, [InputKind::Down(MIDDLE), InputKind::Up(MIDDLE)]);
    assert_eq!(
        input(&mut engine, InputKind::Up(MIDDLE), 21),
        Decision::default()
    );
}

#[test]
fn resolving_near_timeout_never_restarts_the_gesture_clock() {
    let mut engine = Engine::new(vec![gesture(1, GestureDirection::Right)]).unwrap();
    swipe(&mut engine, 5);
    let deadline = 1 + u64::from(crate::GESTURE_START_MS);
    assert_eq!(engine.advance_time(deadline - 1), Decision::default());
    resolve(&mut engine);
    assert_eq!(engine.next_deadline_ms(), Some(deadline));
    assert_eq!(
        engine.advance_time(deadline).replay,
        [InputKind::Down(MIDDLE)]
    );
    assert!(engine.gesture_session().is_none());
    engine.pointer_moved((250, 100), deadline + 1);
    assert_eq!(
        input(&mut engine, InputKind::Up(MIDDLE), deadline + 2),
        Decision::default()
    );
}

#[test]
fn conditions_pointer_scopes_and_late_candidates_prevent_resuming_a_stroke() {
    let right = gesture(1, GestureDirection::Right);
    let mut regional = right.clone();
    regional
        .conditions
        .push(TriggerCondition::PointerRegion(PointerRegion::Rectangle(
            ScreenRect {
                left: 0,
                top: 0,
                right: 500,
                bottom: 500,
            },
        )));
    let mut scoped = right.clone();
    scoped.pointer_scope.allow.push("code".into());
    let mut late = gesture(2, GestureDirection::Left);
    late.process_scope.deny.push("notepad".into());
    let mut hold = gesture(3, GestureDirection::Down);
    hold.activation = Activation::Hold {
        button: MIDDLE,
        duration_ms: 400,
    };
    for specs in [
        vec![regional],
        vec![scoped],
        vec![right.clone(), late],
        vec![right, hold],
    ] {
        for distance in [4, 60] {
            let mut engine = Engine::new(specs.clone()).unwrap();
            engine
                .set_pointer_context(Some("code"), WindowRole::Application)
                .unwrap();
            swipe(&mut engine, distance);
            resolve(&mut engine);
            assert!(engine.gesture_session().is_none());
            release(&mut engine, &[]);
        }
    }
}

#[test]
fn a_guarded_fallback_cannot_resume_when_the_process_becomes_known() {
    let left = gesture(2, GestureDirection::Left);
    let mut unavailable = left.clone();
    unavailable.id = 3;
    unavailable.process_scope.allow.push("chrome".into());
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(
            vec![gesture(1, GestureDirection::Right), left],
            Default::default(),
            FallbackPolicy {
                unavailable: vec![unavailable],
                protected: [2].into(),
            },
        )
        .unwrap();
    swipe(&mut engine, 60);
    engine
        .resolve_foreground_context(Some("code"), WindowRole::Application)
        .unwrap();
    release(&mut engine, &[]);
}
