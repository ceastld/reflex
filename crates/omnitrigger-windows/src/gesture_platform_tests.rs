//! 手势的平台事件序列测试，不安装 Hook，也不向桌面发送输入。
use super::gesture_trail::TrailEvent;
use super::*;
use omnitrigger_core::{Activation, GestureDirection, GestureShape};

const RIGHT: Button = Button::Mouse(MouseButton::Right);
const MIDDLE: Button = Button::Mouse(MouseButton::Middle);

fn setup() -> (ThreadState, Receiver<BackendEvent>) {
    let shape =
        GestureShape::from_directions(&[GestureDirection::Down, GestureDirection::Right]).unwrap();
    setup_gesture(RIGHT, shape)
}

fn setup_gesture(button: Button, shape: GestureShape) -> (ThreadState, Receiver<BackendEvent>) {
    let (sender, receiver) = mpsc::sync_channel(EVENT_CAPACITY);
    let mut state = ThreadState::new(sender);
    state.test_foreground = Some(foreground_context::Identity { hwnd: 100, pid: 10 });
    state.gesture_trail = Some(GestureTrail::default());
    state.command(BackendCommand::SetBindings(vec![gesture(button, shape)]));
    (state, receiver)
}

fn gesture(button: Button, shape: GestureShape) -> TriggerSpec {
    TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 7,
        held: vec![],
        activation: Activation::Gesture { button, shape },
    }
}

fn triggered(events: &Receiver<BackendEvent>) -> Vec<u64> {
    events
        .try_iter()
        .filter_map(|event| match event {
            BackendEvent::Triggered { id, .. } => Some(id),
            _ => None,
        })
        .collect()
}

#[test]
fn drawn_gesture_triggers_on_release_with_both_edges_consumed() {
    let (mut state, events) = setup();
    assert!(
        state
            .input_at(Some(InputKind::Down(RIGHT)), None, Some((100, 100)), 0)
            .consume
    );
    let mut now = 0;
    for y in (104..=220).step_by(4) {
        now += 2;
        let moved = state.input_at(None, None, Some((100, y)), now);
        assert!(!moved.consume && moved.replay_kinds.is_empty());
    }
    for x in (104..=220).step_by(4) {
        now += 2;
        state.input_at(None, None, Some((x, 220)), now);
    }
    assert!(triggered(&events).is_empty());
    let release = state.input_at(Some(InputKind::Up(RIGHT)), None, Some((220, 220)), now + 5);
    assert!(release.consume && release.replay_kinds.is_empty());
    assert_eq!(triggered(&events), [7]);
    assert!(state.owned_press.is_empty());
    assert_eq!(state.engine.gesture_session(), None);
}

#[test]
fn click_and_still_hold_return_the_original_press() {
    let (mut state, events) = setup();
    state.input_at(Some(InputKind::Down(RIGHT)), None, Some((100, 100)), 0);
    let click = state.input_at(Some(InputKind::Up(RIGHT)), None, Some((102, 100)), 30);
    assert!(click.consume);
    assert_eq!(
        click.replay_kinds,
        vec![InputKind::Down(RIGHT), InputKind::Up(RIGHT)]
    );

    state.input_at(Some(InputKind::Down(RIGHT)), None, Some((100, 100)), 100);
    assert_eq!(
        state.engine.next_deadline_ms(),
        Some(100 + u64::from(omnitrigger_core::GESTURE_START_MS))
    );
    assert!(state.advance_time_at(599).replay_kinds.is_empty());
    assert_eq!(
        state.advance_time_at(600).replay_kinds,
        vec![InputKind::Down(RIGHT)]
    );
    let drag = state.input_at(None, None, Some((300, 100)), 610);
    assert!(!drag.consume && drag.replay_kinds.is_empty());
    let release = state.input_at(Some(InputKind::Up(RIGHT)), None, Some((300, 100)), 620);
    assert!(!release.consume && release.replay_kinds.is_empty());
    assert!(triggered(&events).is_empty());
    assert!(state.gesture_trail.as_ref().unwrap().events().is_empty());
}

// 和真实鼠标包一样，最后一个位置仅由 Up 携带。整段手势不应提前执行或回放。
fn check_middle_trail(points: &[(i32, i32)], template: GestureShape, first_visible: usize) {
    let (mut state, events) = setup_gesture(MIDDLE, template);
    for (i, &point) in points.iter().enumerate() {
        let last = i + 1 == points.len();
        let kind = if i == 0 {
            Some(InputKind::Down(MIDDLE))
        } else if last {
            Some(InputKind::Up(MIDDLE))
        } else {
            None
        };
        let outcome = state.input_at(kind, None, Some(point), i as u64 * 10);
        assert_eq!(outcome.consume, kind.is_some());
        assert!(outcome.replay_kinds.is_empty());
        assert_eq!(
            state.gesture_trail.as_ref().unwrap().events().is_empty(),
            i < first_visible
        );
        if !last {
            assert!(triggered(&events).is_empty());
        }
    }
    assert_eq!(triggered(&events), [7]);
    assert!(state.owned_press.is_empty() && state.engine.gesture_session().is_none());
    let mut expected = vec![TrailEvent::Begin { origin: points[0] }];
    expected.extend(points[1..].iter().copied().map(TrailEvent::Point));
    expected.push(TrailEvent::End {
        matched: true,
        point: *points.last().unwrap(),
    });
    assert_eq!(state.gesture_trail.as_ref().unwrap().events(), expected);
}

#[test]
fn small_middle_c_only_publishes_the_full_trail_on_a_successful_release() {
    let template =
        GestureShape::from_polyline(&[(75, 0), (20, 0), (0, 30), (0, 70), (20, 100), (75, 100)])
            .unwrap();
    let points = [
        (10, 4),
        (7, 0),
        (3, 0),
        (0, 4),
        (0, 9),
        (4, 13),
        (9, 13),
        (12, 12),
    ];
    check_middle_trail(&points, template, 7);
}

#[test]
fn middle_up_carries_the_final_leg_or_starts_and_finishes_the_stroke() {
    let corner =
        GestureShape::from_directions(&[GestureDirection::Left, GestureDirection::Up]).unwrap();
    check_middle_trail(&[(40, 40), (34, 41), (30, 40), (0, 40), (0, 0)], corner, 3);
    let left = GestureShape::from_directions(&[GestureDirection::Left]).unwrap();
    check_middle_trail(&[(40, 0), (36, 0), (0, 0)], left, 2);
}

#[test]
fn pending_cancellation_is_invisible_and_a_started_miss_still_ends_unmatched() {
    let (mut state, events) = setup();
    state.input_at(Some(InputKind::Down(RIGHT)), None, Some((8, 9)), 0);
    state.input_at(None, None, Some((10, 9)), 1);
    state.command(BackendCommand::SetEnabled(false));
    state.sync_gesture_trail(false, None);
    state.input_at(Some(InputKind::Up(RIGHT)), None, Some((10, 9)), 2);
    assert!(state.gesture_trail.as_ref().unwrap().events().is_empty());
    state.command(BackendCommand::SetEnabled(true));
    state.input_at(Some(InputKind::Down(RIGHT)), None, Some((50, 0)), 3);
    state.input_at(None, None, Some((20, 0)), 4);
    state.input_at(Some(InputKind::Up(RIGHT)), None, Some((0, 0)), 5);
    assert!(triggered(&events).is_empty());
    let trail = state.gesture_trail.as_ref().unwrap().events();
    assert_eq!(trail.first(), Some(&TrailEvent::Begin { origin: (50, 0) }));
    assert_eq!(
        trail.last(),
        Some(&TrailEvent::End {
            matched: false,
            point: (0, 0)
        })
    );
}

const PRACTICE_WINDOW: isize = 0x7755;
const PRACTICE_BOUNDS: [i32; 4] = [40, 30, 110, 100];
const V: [(i32, i32); 3] = [(40, 40), (60, 80), (80, 40)];

fn practice_pad() -> (
    ThreadState,
    Receiver<BackendEvent>,
    crate::GesturePracticePad,
) {
    let (mut state, events) = setup_gesture(MIDDLE, GestureShape::from_polyline(&V).unwrap());
    state.test_foreground = Some(foreground_context::Identity {
        hwnd: PRACTICE_WINDOW as usize,
        pid: 10,
    });
    let pad = state.pointer.practice.bind(PRACTICE_WINDOW);
    pad.set_bounds(PRACTICE_BOUNDS);
    (state, events, pad)
}

fn middle_packet(state: &mut ThreadState, kind: Option<InputKind>, point: (i32, i32), at: u64) {
    let outcome = state.input_at(kind, None, Some(point), at);
    assert_eq!(outcome.consume, kind.is_some());
    assert!(outcome.replay_kinds.is_empty());
    if kind == Some(InputKind::Up(MIDDLE)) {
        assert!(!state.owned_press.contains(&MIDDLE));
        assert!(!state.physical_held.contains(&MIDDLE));
        assert_eq!(state.engine.gesture_session(), None);
    }
}

fn daily_configuration(inbox: Option<&crate::GestureMissInbox>) -> BackendCommand {
    BackendCommand::SetTriggerConfiguration {
        bindings: vec![gesture(MIDDLE, GestureShape::from_polyline(&V).unwrap())],
        excluded_applications: Default::default(),
        fallback_policy: Default::default(),
        gesture_misses: inbox.cloned(),
    }
}

fn horizontal_miss(state: &mut ThreadState, at: u64) {
    middle_packet(state, Some(InputKind::Down(MIDDLE)), V[0], at);
    middle_packet(state, Some(InputKind::Up(MIDDLE)), V[2], at + 1);
    assert!(state.engine.take_gesture_miss().is_none());
}

#[test]
fn daily_miss_keeps_only_the_latest_shape_without_changing_trail_or_actions() {
    let (mut state, events) = setup();
    let inbox = crate::GestureMissInbox::default();
    state.command(daily_configuration(Some(&inbox)));
    horizontal_miss(&mut state, 1);
    let hook = [(0, 0), (10, 20), (20, 0), (20, 2), (22, 2), (22, 4)];
    middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), hook[0], 10);
    for &point in &hook[1..5] {
        middle_packet(&mut state, None, point, 20);
    }
    let before = Instant::now();
    middle_packet(&mut state, Some(InputKind::Up(MIDDLE)), hook[5], 30);
    let after = Instant::now();
    assert_eq!(
        state.gesture_trail.as_ref().unwrap().events().last(),
        Some(&TrailEvent::End {
            matched: false,
            point: hook[5]
        })
    );
    assert!(events
        .try_iter()
        .all(|e| matches!(e, BackendEvent::PointerPressed { .. })));
    // 后续正常命中仍只派发一次，不改写最近一次漏判。
    middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), V[0], 40);
    middle_packet(&mut state, None, V[1], 50);
    middle_packet(&mut state, Some(InputKind::Up(MIDDLE)), V[2], 60);
    assert_eq!(triggered(&events), [7]);
    assert_eq!(format!("{inbox:?}"), "GestureMissInbox { .. }");
    let (at, miss) = inbox.take().unwrap();
    assert!((before..=after).contains(&at));
    assert_eq!(
        miss.shape(),
        GestureShape::from_polyline(&[hook[0], hook[1], hook[2], hook[5]]).unwrap()
    );
    assert_eq!(miss.ending(), omnitrigger_core::GestureEnding::Hook);
    assert_eq!(miss.candidates().collect::<Vec<_>>(), [7]);
    assert!(inbox.take().is_none());
}

#[test]
fn miss_inbox_changes_only_when_configuration_is_accepted() {
    let (mut state, events) = setup();
    let old = crate::GestureMissInbox::default();
    let new = crate::GestureMissInbox::default();
    state.command(daily_configuration(Some(&old)));
    let mut invalid = daily_configuration(Some(&new));
    if let BackendCommand::SetTriggerConfiguration { bindings, .. } = &mut invalid {
        bindings.push(bindings[0].clone());
    }
    state.command(invalid);
    assert!(matches!(events.try_recv(), Ok(BackendEvent::Error(_))));
    horizontal_miss(&mut state, 1);
    assert!(old.take().is_some() && new.take().is_none());
    state.command(daily_configuration(Some(&new)));
    horizontal_miss(&mut state, 10);
    assert!(new.take().is_some() && old.take().is_none());

    let plain = gesture(MIDDLE, GestureShape::from_polyline(&V).unwrap());
    for command in [
        BackendCommand::SetBindings(vec![plain]),
        daily_configuration(None),
    ] {
        state.command(daily_configuration(Some(&new)));
        state.command(command);
        horizontal_miss(&mut state, 20);
        assert!(old.take().is_none() && new.take().is_none());
    }
}

#[test]
fn practice_recording_and_panel_owned_prefixes_cannot_publish_daily_misses() {
    let (mut state, events, pad) = practice_pad();
    let inbox = crate::GestureMissInbox::default();
    state.command(daily_configuration(Some(&inbox)));
    horizontal_miss(&mut state, 1);
    assert!(events
        .try_iter()
        .any(|e| matches!(e, BackendEvent::GesturePractice { .. })));
    drop(pad);
    state.command(BackendCommand::StartRecording);
    horizontal_miss(&mut state, 10);
    assert!(events
        .try_iter()
        .any(|e| matches!(e, BackendEvent::Recorded(_))));

    // 面板接管的方向键没有进入核心。在中键之前释放它也不能把这笔当作单独按下。
    state.command(BackendCommand::SetPanelWindow(Some(42)));
    let left = Button::Key(0x25);
    assert!(
        state
            .input_at(Some(InputKind::Down(left)), None, None, 20)
            .consume
    );
    assert!(state.panel_consumed.contains(&left));
    middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), V[0], 21);
    assert_eq!(state.engine.gesture_session(), Some((MIDDLE, false)));
    assert!(
        state
            .input_at(Some(InputKind::Up(left)), None, None, 22)
            .consume
    );
    middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), V[0], 23);
    middle_packet(&mut state, Some(InputKind::Up(MIDDLE)), V[2], 24);
    assert!(inbox.take().is_none());
    horizontal_miss(&mut state, 30);
    assert!(inbox.take().is_some());
}

#[test]
fn only_physical_packets_reach_the_miss_inbox_even_with_a_full_event_queue() {
    let (mut state, _) = setup();
    // 唯一的通知位置会由真实的 PointerPressed 占用。
    let (sender, events) = mpsc::sync_channel(1);
    state.events = sender;
    let inbox = crate::GestureMissInbox::default();
    state.command(daily_configuration(Some(&inbox)));
    install_input_state(state);
    for (injected, tag, physical) in [
        (true, 0, false),
        (false, REPLAY_TAG, false),
        (false, SHORTCUT_TAG, false),
        (false, PRIORITY_PROBE_TAG, false),
        (false, 0, true),
    ] {
        for (kind, pointer) in [
            (InputKind::Down(MIDDLE), V[0]),
            (InputKind::Up(MIDDLE), V[2]),
        ] {
            let packet = MousePacket {
                kind: Some(kind),
                movement: false,
                pointer,
                injected,
                tag,
            };
            assert_eq!(process_mouse_packet_at(packet, 1, Some(1)), physical);
        }
        assert_eq!(inbox.take().is_some(), physical);
    }
    STATE.with(|slot| assert!(!slot.borrow().as_ref().unwrap().overflow_reported));
    clear_input_state();
    assert!(matches!(
        events.try_recv(),
        Ok(BackendEvent::PointerPressed { .. })
    ));
    assert!(events.try_recv().is_err());
}

#[test]
fn practice_middle_reports_only_the_finished_trace_and_original_start_deadline() {
    let deadline = u64::from(omnitrigger_core::GESTURE_START_MS);
    for (bend_at, expected_late) in [(deadline - 1, false), (deadline, true)] {
        let (mut state, events, pad) = practice_pad();
        middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), V[0], 0);
        state.apply_process_context(
            state.test_foreground.unwrap(),
            state.foreground_epoch,
            Some("omnitrigger.exe"),
            omnitrigger_core::WindowRole::Unknown,
        );
        assert_eq!(state.engine.gesture_session(), None);
        pad.set_bounds(PRACTICE_BOUNDS);
        middle_packet(&mut state, None, V[1], bend_at);
        assert_eq!(state.engine.gesture_session(), None);
        assert!(events
            .try_iter()
            .all(|e| matches!(e, BackendEvent::PointerPressed { .. })));
        // 重绘后松手点仍在画板内。最后一段只有 Up 包，按下后已超过起步时限。
        pad.set_bounds([35, 30, 105, 100]);
        middle_packet(
            &mut state,
            Some(InputKind::Up(MIDDLE)),
            V[2],
            deadline + 100,
        );
        let BackendEvent::GesturePractice {
            token, trace, late, ..
        } = events.try_recv().unwrap()
        else {
            panic!("松手应只返回本次练习轨迹");
        };
        assert!(pad.accepts(token));
        assert_eq!(late, expected_late);
        assert_eq!(trace.origin(), V[0]);
        assert_eq!(trace.shape(), GestureShape::from_polyline(&V));
        assert!(events.try_recv().is_err());
    }
}

#[test]
fn practice_middle_cancellation_drains_release_and_leaves_the_next_gesture_alone() {
    enum Cancel {
        Outside,
        Focus,
        Replace,
        Pause,
        Record,
        ReplayFailure,
    }
    use Cancel::*;
    for reason in [Outside, Focus, Replace, Pause, Record, ReplayFailure] {
        let (mut state, events, mut pad) = practice_pad();
        let foreground = state.test_foreground;
        middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), V[0], 1);
        middle_packet(&mut state, None, V[1], 10);
        let mut end = V[2];
        match reason {
            Outside => end.0 = PRACTICE_BOUNDS[2],
            Focus => {
                state.test_foreground.as_mut().unwrap().hwnd += 1;
                state.check_foreground();
                state.test_foreground = foreground;
            }
            Replace => {
                pad = state.pointer.practice.bind(PRACTICE_WINDOW);
                pad.set_bounds(PRACTICE_BOUNDS);
            }
            Pause => state.command(BackendCommand::SetEnabled(false)),
            Record => state.command(BackendCommand::StartRecording),
            ReplayFailure => state.replay_failed(&[InputKind::Down(MIDDLE)]),
        }
        middle_packet(&mut state, Some(InputKind::Up(MIDDLE)), end, 20);
        assert!(events
            .try_iter()
            .all(|e| matches!(e, BackendEvent::PointerPressed { .. })));
        if let Some(session) = &state.recording {
            assert!(!session.preexisting.contains(&MIDDLE));
            state.command(BackendCommand::CancelRecording);
        }
        if !state.enabled {
            state.command(BackendCommand::SetEnabled(true));
        }

        // 日常手势从画板外按下、画板内松手，仍由原引擎识别。
        assert!(pad.accepts(pad.token()));
        middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), (10, 40), 30);
        assert_eq!(state.engine.gesture_session(), Some((MIDDLE, false)));
        middle_packet(&mut state, None, (30, 80), 40);
        middle_packet(&mut state, Some(InputKind::Up(MIDDLE)), (50, 40), 50);
        assert_eq!(triggered(&events), [7]);
    }
}

#[test]
fn practice_middle_preserves_a_small_wheel_nudge_and_suppresses_repeated_scrolling() {
    for (deltas, completed) in [([4, -5], true), ([4, -6], false), ([120, 120], false)] {
        let (mut state, events, _pad) = practice_pad();
        middle_packet(&mut state, Some(InputKind::Down(MIDDLE)), V[0], 0);
        middle_packet(&mut state, None, V[1], 10);
        for delta in deltas {
            let wheel = InputKind::Wheel {
                axis: Axis::Vertical,
                delta,
            };
            middle_packet(&mut state, Some(wheel), V[1], 20);
        }
        middle_packet(&mut state, Some(InputKind::Up(MIDDLE)), V[2], 30);
        let strokes = events
            .try_iter()
            .filter(|e| !matches!(e, BackendEvent::PointerPressed { .. }))
            .collect::<Vec<_>>();
        assert_eq!(strokes.len(), usize::from(completed));
        assert!(strokes
            .iter()
            .all(|e| matches!(e, BackendEvent::GesturePractice { .. })));
    }
}

#[test]
fn practice_middle_does_not_hide_an_interrupt_from_a_held_button() {
    let (mut state, events) = setup_gesture(RIGHT, GestureShape::from_polyline(&V).unwrap());
    state.test_foreground = Some(foreground_context::Identity {
        hwnd: PRACTICE_WINDOW as usize,
        pid: 10,
    });
    let pad = state.pointer.practice.bind(PRACTICE_WINDOW);
    pad.set_bounds(PRACTICE_BOUNDS);
    state.input_at(Some(InputKind::Down(RIGHT)), None, Some(V[0]), 0);
    state.input_at(None, None, Some(V[1]), 10);
    assert_eq!(state.engine.gesture_session(), Some((RIGHT, true)));
    state.input_at(Some(InputKind::Down(MIDDLE)), None, Some(V[1]), 20);
    assert!(state.practice.origin().is_none());
    assert_eq!(state.engine.gesture_session(), None);
    state.input_at(Some(InputKind::Up(MIDDLE)), None, Some(V[2]), 30);
    state.input_at(Some(InputKind::Up(RIGHT)), None, Some(V[2]), 40);
    assert!(events
        .try_iter()
        .all(|e| matches!(e, BackendEvent::PointerPressed { .. })));
}
