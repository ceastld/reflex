//! 合成鼠标包只检查 Hook 决策和通知，不向系统提交回放。
use super::*;
use omnitrigger_core::{Activation, GestureDirection, GestureShape, WindowRole};

const WINDOW: foreground_context::Identity = foreground_context::Identity { hwnd: 100, pid: 10 };
const MIDDLE: Button = Button::Mouse(MouseButton::Middle);
const DOWN: InputKind = InputKind::Down(MIDDLE);
const UP: InputKind = InputKind::Up(MIDDLE);

fn fixture(exclusions: ExcludedApplications) -> (ThreadState, Receiver<BackendEvent>) {
    let (tx, rx) = mpsc::sync_channel(EVENT_CAPACITY);
    let mut state = ThreadState::new(tx);
    state.test_foreground = Some(WINDOW);
    state.update_foreground_identity(WINDOW);
    let gesture = TriggerSpec {
        id: 1,
        activation: Activation::Gesture {
            button: MIDDLE,
            shape: GestureShape::from_directions(&[GestureDirection::Right]).unwrap(),
        },
        held: vec![],
        keyboard: Default::default(),
        wheel: Default::default(),
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: Default::default(),
    };
    let mut key = gesture.clone();
    key.id = 2;
    key.activation = Activation::Press(Button::Key(75));
    key.process_scope.allow.push("editor".into());
    state
        .engine
        .replace_trigger_configuration(vec![gesture, key], exclusions)
        .unwrap();
    (state, rx)
}

fn press(state: &mut ThreadState, rx: &Receiver<BackendEvent>, ms: u64, consume: bool) {
    let down = state.input_at(Some(DOWN), None, Some((100, 100)), ms);
    assert_eq!(down.consume, consume);
    assert!(down.replay_kinds.is_empty());
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendEvent::PointerPressed { .. })
    ));
}

fn resolve(state: &mut ThreadState, name: &str) {
    state.apply_process_context(
        WINDOW,
        state.foreground_epoch,
        Some(name),
        WindowRole::Application,
    );
}

fn expect_hit(rx: &Receiver<BackendEvent>) {
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendEvent::Triggered {
            id: 1,
            foreground: 100,
            pointer: Some((180, 100))
        })
    ));
    assert!(rx.try_recv().is_err());
}

#[test]
fn failed_lookup_retries_in_the_same_window_without_polling_forever() {
    let exclusions = ExcludedApplications::new(vec!["excluded".into()]).unwrap();
    let (mut state, _rx) = fixture(exclusions);
    let epoch = state.foreground_epoch;
    for (delay, wake) in [(50, 50), (200, 200), (1000, 1000), (5000, INFINITE)] {
        state.apply_process_context(WINDOW, epoch, None, WindowRole::Unknown);
        let last = state.last_context_probe.unwrap();
        assert_eq!(state.context_wait_ms(last), wake);
        let due = last + Duration::from_millis(delay);
        assert!(state
            .process_context_probe(due - Duration::from_millis(1))
            .is_none());
        assert_eq!(
            state.process_context_probe(due),
            Some((WINDOW, epoch, None))
        );
        assert!(!state.process_resolved);
    }
    resolve(&mut state, "editor.exe");
    assert!(state.process_resolved);
    assert_eq!(state.context_wait_ms(Instant::now()), INFINITE);
    assert!(state
        .process_context_probe(Instant::now() + Duration::from_secs(10))
        .is_none());
}

#[test]
fn switching_windows_aborts_backoff_and_rejects_a_late_success() {
    let (mut state, _rx) = fixture(Default::default());
    let old_epoch = state.foreground_epoch;
    state.apply_process_context(WINDOW, old_epoch, None, WindowRole::Unknown);
    let next = foreground_context::Identity { hwnd: 200, pid: 11 };
    state.update_foreground_identity(next);
    state.apply_process_context(WINDOW, old_epoch, Some("old.exe"), WindowRole::Application);
    assert_eq!(
        state.process_context_probe(Instant::now()),
        Some((next, state.foreground_epoch, None))
    );
    assert!(state.engine.foreground_process().is_none());
}

#[test]
fn resolving_before_gesture_start_keeps_the_click_or_fires_once_on_release() {
    for end in [104, 180] {
        let (mut state, rx) = fixture(Default::default());
        press(&mut state, &rx, 0, true);
        let movement = state.input_at(None, None, Some((104, 100)), 5);
        assert!(movement.replay_kinds.is_empty());
        resolve(&mut state, "editor.exe");
        assert_eq!(state.engine.gesture_session(), Some((MIDDLE, false)));
        assert!(rx.try_recv().is_err());
        let up = state.input_at(Some(UP), None, Some((end, 100)), 10);
        state.kill_hold_timer();
        assert!(up.consume);
        if end == 104 {
            assert_eq!(up.replay_kinds, [DOWN, UP]);
            assert!(rx.try_recv().is_err());
        } else {
            assert!(up.replay_kinds.is_empty());
            expect_hit(&rx);
        }
    }
}

#[test]
fn resolving_after_an_unknown_process_only_affects_new_presses() {
    for (name, allowed) in [("editor.exe", true), ("excluded.exe", false)] {
        let exclusions = ExcludedApplications::new(vec!["excluded".into()]).unwrap();
        let (mut state, rx) = fixture(exclusions);
        state.apply_process_context(WINDOW, state.foreground_epoch, None, WindowRole::Unknown);
        press(&mut state, &rx, 0, false);
        resolve(&mut state, name);
        let up = state.input_at(Some(UP), None, Some((180, 100)), 10);
        assert!(!up.consume && up.replay_kinds.is_empty());
        assert!(rx.try_recv().is_err());

        press(&mut state, &rx, 20, allowed);
        let up = state.input_at(Some(UP), None, Some((180, 100)), 30);
        assert_eq!(up.consume, allowed);
        assert!(up.replay_kinds.is_empty());
        if allowed {
            expect_hit(&rx);
        } else {
            assert!(rx.try_recv().is_err());
        }
    }
}
