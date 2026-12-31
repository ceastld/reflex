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
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 7,
        held: vec![],
        activation: Activation::Gesture { button, shape },
    }]));
    (state, receiver)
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
