use super::*;
use omnitrigger_core::{
    Activation, GestureShape, ProcessScope, WheelDirection, WheelPolicy, WindowRole,
    GESTURE_START_MS,
};

const SIDE: Button = Button::Mouse(MouseButton::X1);
const MIDDLE: Button = Button::Mouse(MouseButton::Middle);
const POINT: (i32, i32) = (20, 30);
fn setup() -> (ThreadState, Receiver<BackendEvent>) {
    let (tx, rx) = mpsc::sync_channel(EVENT_CAPACITY);
    let mut state = ThreadState::new(tx);
    state.pointer.store(POINT);
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        id: 7,
        held: vec![SIDE],
        activation: Activation::Wheel(WheelDirection::Up),
        wheel: WheelPolicy::Packet,
        keyboard: Default::default(),
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: ProcessScope {
            allow: vec!["reader".into()],
            ..Default::default()
        },
    }]));
    (state, rx)
}
fn snapshot(point: (i32, i32), age_ms: u64) -> pointer_context::Snapshot {
    pointer_context::Snapshot {
        point,
        identity: foreground_context::Identity {
            hwnd: 123,
            pid: 456,
        },
        name: Some("reader".into()),
        role: WindowRole::Application,
        observed: Instant::now() - Duration::from_millis(age_ms),
    }
}
fn sample(state: &mut ThreadState) {
    state.apply_pointer_context(snapshot(POINT, 0), state.foreground_epoch);
}

const FALLBACK_KEY: Button = Button::Key(0x4d);

fn fallback_state() -> (ThreadState, Receiver<BackendEvent>, TriggerSpec) {
    let (tx, events) = mpsc::sync_channel(EVENT_CAPACITY);
    let foreground = foreground_context::Identity { hwnd: 100, pid: 10 };
    let mut state = ThreadState::from_context(
        tx,
        Arc::new(PointerSnapshot::default()),
        WheelInputPolicy::Unfiltered,
        foreground,
        None,
    );
    state.test_foreground = Some(foreground);
    state.pointer.store(POINT);
    let global = TriggerSpec {
        id: 1,
        held: vec![],
        activation: Activation::Press(FALLBACK_KEY),
        wheel: Default::default(),
        keyboard: Default::default(),
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: Default::default(),
    };
    (state, events, global)
}

#[test]
fn fallback_policy_requests_both_contexts_and_set_bindings_clears_the_guard() {
    let (mut state, events, global) = fallback_state();
    let foreground = state.test_foreground.unwrap();
    let key = FALLBACK_KEY;
    let mut scoped = global.clone();
    scoped.id = 2;
    scoped.process_scope.identity = omnitrigger_core::ProcessIdentity::ShellContext;
    scoped.process_scope.allow.push("Chrome.exe".into());
    scoped.pointer_scope.allow.push("reader.exe".into());
    state.command(BackendCommand::SetTriggerConfiguration {
        bindings: vec![global.clone()],
        excluded_applications: Default::default(),
        gesture_misses: None,
        fallback_policy: FallbackPolicy {
            unavailable: vec![scoped],
            protected: BTreeSet::from([global.id]),
        },
    });
    // 唯一可执行绑定没有范围，前台、外壳角色与指针采样仅由回退保护要求。
    let required = state.diagnostics();
    assert!(required.process_context_required && required.pointer_context_required);
    assert!(state.needs_shell_poll());
    state.apply_process_context(
        foreground,
        state.foreground_epoch,
        Some("chrome"),
        WindowRole::Application,
    );
    sample(&mut state);
    let tap = |state: &mut ThreadState, at, consume| {
        for (kind, time) in [(InputKind::Down(key), at), (InputKind::Up(key), at + 1)] {
            let outcome = state.input_at(Some(kind), None, None, time);
            assert_eq!(outcome.consume, consume);
            assert!(outcome.replay_kinds.is_empty());
        }
    };
    tap(&mut state, 10, false);
    assert!(events.try_recv().is_err());

    let mut other = snapshot(POINT, 0);
    other.name = Some("other".into());
    state.apply_pointer_context(other, state.foreground_epoch);
    tap(&mut state, 20, true);
    assert!(matches!(
        events.try_recv(),
        Ok(BackendEvent::Triggered { id: 1, .. })
    ));
    sample(&mut state);
    tap(&mut state, 30, false);
    assert!(events.try_recv().is_err());

    // 同一前台和按键，回到旧接口时不沿用这批保护。
    state.command(BackendCommand::SetBindings(vec![global]));
    let required = state.diagnostics();
    assert!(!required.process_context_required && !required.pointer_context_required);
    assert!(!state.needs_shell_poll());
    tap(&mut state, 40, true);
    assert!(matches!(
        events.try_recv(),
        Ok(BackendEvent::Triggered { id: 1, .. })
    ));
    assert!(events.try_recv().is_err());
}

#[test]
fn fallback_policy_reloads_raw_image_names_and_drops_them_on_window_change() {
    let (mut state, events, global) = fallback_state();
    let mut scoped = global.clone();
    scoped.id = 2;
    scoped.process_scope.allow.push("demo.exe.exe".into());
    scoped.pointer_scope.allow.push("reader.exe.exe".into());
    let configure = || BackendCommand::SetTriggerConfiguration {
        bindings: vec![global.clone()],
        excluded_applications: Default::default(),
        gesture_misses: None,
        fallback_policy: FallbackPolicy {
            unavailable: vec![scoped.clone()],
            protected: BTreeSet::from([global.id]),
        },
    };
    state.command(configure());
    let (identity, epoch, cached) = state.process_context_probe(Instant::now()).unwrap();
    assert!(cached.is_none());
    let image = "Demo.EXE.exe";
    state.apply_process_context(identity, epoch, Some(image), WindowRole::Application);
    let mut pointer = snapshot(POINT, 0);
    pointer.name = Some("Reader.EXE.exe".into());
    state.apply_pointer_context(pointer, epoch);

    // 重下发时原窗口未变，角色识别与核心均须拿到完整的原始文件名。
    state.command(configure());
    let (window, generation, cached) = state.process_context_probe(Instant::now()).unwrap();
    assert_eq!(cached.as_deref(), Some(image));
    state.apply_process_context(
        window,
        generation,
        cached.as_deref(),
        WindowRole::Application,
    );
    assert_eq!(state.engine.foreground_process(), Some("demo.exe"));
    assert_eq!(state.engine.pointer_process(), Some("reader.exe"));
    assert_eq!(
        state.pointer_context.as_ref().unwrap().name.as_deref(),
        Some("Reader.EXE.exe")
    );
    for kind in [InputKind::Down(FALLBACK_KEY), InputKind::Up(FALLBACK_KEY)] {
        let outcome = state.input_at(Some(kind), None, None, 10);
        assert!(!outcome.consume && outcome.replay_kinds.is_empty());
    }
    assert!(events.try_recv().is_err());

    // HWND 被其他进程复用，迟到的旧采样也不能把缓存重新填回去。
    state.update_foreground_identity(foreground_context::Identity {
        pid: 99,
        ..identity
    });
    state.apply_process_context(identity, epoch, Some(image), WindowRole::Application);
    assert!(state
        .process_context_probe(Instant::now())
        .unwrap()
        .2
        .is_none());
    assert!(state.pointer_context.is_none());
}

#[test]
fn pointer_context_backend_freezes_foreground_independently_of_the_matching_window() {
    let (mut state, events) = setup();
    sample(&mut state);
    let expected_foreground = state.foreground as isize;
    assert!(
        state
            .input_at(Some(InputKind::Down(SIDE)), None, Some(POINT), 1)
            .consume
    );
    assert!(
        state
            .input_at(
                Some(InputKind::Wheel {
                    axis: Axis::Vertical,
                    delta: 15
                }),
                None,
                Some(POINT),
                2
            )
            .consume
    );
    let hits: Vec<_> = events
        .try_iter()
        .filter_map(|event| match event {
            BackendEvent::Triggered {
                id,
                pointer,
                foreground,
            } => Some((id, pointer, foreground)),
            _ => None,
        })
        .collect();
    assert_eq!(hits, [(7, Some(POINT), expected_foreground)]);
    assert_eq!(state.diagnostics().pointer_window, Some(123));
    assert_eq!(state.foreground as isize, expected_foreground);
}

#[test]
fn pointer_context_backend_rejects_stale_epoch_point_and_expired_probe() {
    let (mut state, _) = setup();
    for (probe, epoch) in [
        (snapshot(POINT, 0), state.foreground_epoch.wrapping_add(1)),
        (snapshot((21, 30), 0), state.foreground_epoch),
        (snapshot(POINT, 250), state.foreground_epoch),
    ] {
        state.apply_pointer_context(probe, epoch);
        assert_eq!(state.engine.pointer_process(), None);
        assert!(state.pointer_context.is_none());
    }
    sample(&mut state);
    assert_eq!(state.engine.pointer_process(), Some("reader"));
}

#[test]
fn pointer_context_backend_invalidates_before_a_new_coordinate_can_trigger() {
    let (mut state, events) = setup();
    sample(&mut state);
    state.input_at(Some(InputKind::Down(SIDE)), None, Some(POINT), 1);
    let changed = state.input_at(
        Some(InputKind::Wheel {
            axis: Axis::Vertical,
            delta: 15,
        }),
        None,
        Some((21, 30)),
        2,
    );
    assert_eq!(state.engine.pointer_process(), None);
    assert_eq!(
        changed.replay_kinds,
        [
            InputKind::Down(SIDE),
            InputKind::Wheel {
                axis: Axis::Vertical,
                delta: 15
            }
        ]
    );
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
    assert!(state.diagnostics().pointer_process.is_none());
}

#[test]
fn pointer_context_backend_expiry_cancels_before_timed_matching() {
    let (mut state, events) = setup();
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        id: 8,
        held: vec![],
        activation: Activation::Hold {
            button: SIDE,
            duration_ms: 300,
        },
        wheel: Default::default(),
        keyboard: Default::default(),
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: ProcessScope {
            allow: vec!["reader".into()],
            ..Default::default()
        },
    }]));
    sample(&mut state);
    state.input_at(Some(InputKind::Down(SIDE)), None, Some(POINT), 1);
    assert_eq!(state.engine.next_hold_deadline_ms(), Some(301));
    state.pointer_context.as_mut().unwrap().observed = Instant::now() - pointer_context::MAX_AGE;
    state.advance_time_at(400);
    assert_eq!(state.engine.pointer_process(), None);
    assert!(state.pointer_context.is_none());
    assert!(state.engine.next_hold_deadline_ms().is_none());
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
}

fn press_middle_with_scoped_hold() -> (ThreadState, Receiver<BackendEvent>) {
    let (mut state, events, mut gesture) = fallback_state();
    gesture.activation = Activation::Gesture {
        button: MIDDLE,
        shape: GestureShape::from_polyline(&[(0, 0), (10, 20), (20, 0)]).unwrap(),
    };
    let hold = TriggerSpec {
        id: 8,
        activation: Activation::Hold {
            button: MIDDLE,
            duration_ms: 300,
        },
        pointer_scope: ProcessScope {
            allow: vec!["reader".into()],
            ..Default::default()
        },
        ..gesture.clone()
    };
    state.command(BackendCommand::SetBindings(vec![hold, gesture]));
    sample(&mut state);
    let down = state.input_at(Some(InputKind::Down(MIDDLE)), None, Some(POINT), 1);
    assert!(down.consume && down.replay_kinds.is_empty());
    assert_eq!(state.engine.next_hold_deadline_ms(), Some(301));
    assert_eq!(state.engine.gesture_session(), Some((MIDDLE, false)));
    (state, events)
}

#[test]
fn pointer_context_backend_first_move_keeps_the_global_middle_gesture() {
    let (mut state, events) = press_middle_with_scoped_hold();
    // 首次移动使原坐标的快照失效，同一个包也越过手势起步距离。
    let moved = state.input_at(None, None, Some((30, 50)), 10);
    assert!(!moved.consume && moved.replay_kinds.is_empty());
    assert!(state.pointer_context.is_none());
    assert_eq!(state.engine.next_hold_deadline_ms(), None);
    assert_eq!(state.engine.gesture_session(), Some((MIDDLE, true)));
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));

    // 末段只有松手包。已及时起笔，即使松手晚于起步窗口也只能触发一次。
    let end = (40, 30);
    let up = state.input_at(Some(InputKind::Up(MIDDLE)), None, Some(end), 600);
    assert!(up.consume && up.replay_kinds.is_empty());
    let hits: Vec<_> = events
        .try_iter()
        .filter_map(|event| match event {
            BackendEvent::Triggered { id, pointer, .. } => Some((id, pointer)),
            _ => None,
        })
        .collect();
    assert_eq!(hits, [(1, Some(end))]);
    assert_eq!(state.engine.gesture_session(), None);
    assert!(state.owned_press.is_empty());
}

#[test]
fn pointer_context_backend_expired_hold_preserves_the_original_gesture_deadline() {
    let (mut state, events) = press_middle_with_scoped_hold();
    state.pointer_context.as_mut().unwrap().observed = Instant::now() - pointer_context::MAX_AGE;
    let expired = state.advance_time_at(301);
    assert!(expired.replay_kinds.is_empty());
    assert!(state.pointer_context.is_none());
    assert_eq!(state.engine.next_hold_deadline_ms(), None);
    let deadline = 1 + u64::from(GESTURE_START_MS);
    assert_eq!(state.engine.next_deadline_ms(), Some(deadline));
    assert!(state.advance_time_at(deadline - 1).replay_kinds.is_empty());
    assert_eq!(
        state.advance_time_at(deadline).replay_kinds,
        [InputKind::Down(MIDDLE)]
    );
    let up = state.input_at(Some(InputKind::Up(MIDDLE)), None, Some(POINT), deadline + 1);
    assert!(!up.consume && up.replay_kinds.is_empty());
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
}
