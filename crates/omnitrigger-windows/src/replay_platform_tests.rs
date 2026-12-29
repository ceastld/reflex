//! 手工回执的假 worker，不运行包括退出收尾在内的任何 SendInput。
use super::super::{BackendCommand, ThreadState};
use super::*;
use omnitrigger_core::{Activation, MouseButton, TriggerSpec};

fn setup() -> (
    ThreadState,
    Receiver<Work>,
    SyncSender<Ack>,
    Receiver<BackendEvent>,
) {
    let (events, receiver) = mpsc::sync_channel(256);
    let mut state = ThreadState::new(events);
    let (jobs, acks) = attach_worker(&mut state);
    (state, jobs, acks, receiver)
}

fn attach_worker(state: &mut ThreadState) -> (Receiver<Work>, SyncSender<Ack>) {
    let (jobs, jobs_rx) = mpsc::sync_channel(1);
    let (acks, acks_rx) = mpsc::sync_channel(1);
    state.replay.worker = Some(Worker {
        jobs,
        acknowledgements: acks_rx,
        stop: Arc::new(Mutex::new(None)),
        handle: None,
    });
    (jobs_rx, acks)
}

fn input(state: &mut ThreadState, kind: InputKind, now: u64) -> bool {
    let outcome = state.input_at(Some(kind), None, Some((100, 100)), now);
    state.queue_outcome(outcome, Some(kind))
}

fn pump(state: &mut ThreadState) {
    let effects = state.replay.pump(state.foreground);
    state.apply_replay_effects(effects);
}

fn job(receiver: &Receiver<Work>) -> Job {
    match receiver.try_recv().unwrap() {
        Work::Submit(job) => job,
        Work::Stop => panic!("提前退出"),
    }
}

fn ack(sender: &SyncSender<Ack>, job: &Job) {
    sender
        .try_send(Ack {
            sequence: job.sequence,
            sent: job.tags.len(),
            elapsed: Duration::ZERO,
            skipped: false,
        })
        .unwrap();
}

#[test]
fn deferred_panel_keys_never_run_after_returning_or_moving_selection() {
    use super::super::{foreground_context::Identity, PointerSnapshot, WheelInputPolicy};
    use crate::PanelKey;

    let tap = |state: &mut ThreadState, key, at| {
        let button = Button::Key(key);
        assert!(input(state, InputKind::Down(button), at));
        assert!(state.panel_consumed.contains(&button));
        assert!(input(state, InputKind::Up(button), at + 1));
        assert!(state.panel_consumed.is_empty());
    };
    for (key, next, expected) in [
        (0x31, Some(0x1b), Some(PanelKey::Escape)),
        (0x0d, Some(0x27), Some(PanelKey::Right)),
        (0x31, None, None),
        (0x32, None, Some(PanelKey::Digit(2))),
    ] {
        let (tx, events) = mpsc::sync_channel(8);
        let foreground = Identity {
            hwnd: 0x55,
            pid: 0x66,
        };
        let mut state = ThreadState::from_context(
            tx,
            Arc::new(PointerSnapshot::default()),
            WheelInputPolicy::Unfiltered,
            foreground,
            None,
        );
        state.test_foreground = Some(foreground);
        state.screen_context_ready = true;
        let (jobs, acks) = attach_worker(&mut state);
        state.command(BackendCommand::SetPanelWindow(Some(0x77)));
        if key == 0x0d {
            tap(&mut state, 0x28, 0);
            assert!(matches!(
                events.try_recv(),
                Ok(BackendEvent::PanelKey(PanelKey::Down))
            ));
        }

        // 挂起先前的回放，期间用户按数字后返回普通页，或按回车后移动到另一项。
        let wheel = InputKind::Wheel {
            axis: omnitrigger_core::Axis::Vertical,
            delta: 60,
        };
        let metadata = BTreeMap::new();
        state
            .replay
            .enqueue(
                vec![replay_input(wheel, &metadata)],
                vec![wheel],
                foreground.hwnd,
                &metadata,
            )
            .unwrap();
        pump(&mut state);
        let previous = job(&jobs);
        tap(&mut state, key, 2);
        state.notify_action(BackendEvent::Triggered {
            id: 9,
            pointer: None,
            foreground: foreground.hwnd as isize,
        });
        assert!(events.try_recv().is_err());
        if let Some(navigation) = next {
            tap(&mut state, navigation, 4);
        } else if expected.is_none() {
            // 同一前台下重新呼出，甚至复用同一面板 HWND，也不能延续旧的编号。
            state.command(BackendCommand::SetPanelWindow(Some(0x77)));
        }
        ack(&acks, &previous);
        pump(&mut state);
        assert!(!state.replay.busy());
        if let Some(key) = expected {
            assert!(
                matches!(events.try_recv(), Ok(BackendEvent::PanelKey(actual)) if actual == key)
            );
        }
        // 仅撤销过时的面板执行键，其他动作保序交付。
        assert!(matches!(
            events.try_recv(),
            Ok(BackendEvent::Triggered { id: 9, .. })
        ));
        assert!(events.try_recv().is_err());
    }
}

#[test]
fn pending_replay_consumes_later_discrete_edges_but_never_mouse_move() {
    let (mut state, jobs, acks, _) = setup();
    let caps = Button::Key(0x14);
    let target = Button::Key(0x57);
    let other = Button::Key(0x51);
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 1,
        held: vec![caps],
        activation: Activation::Press(target),
    }]));
    assert!(input(&mut state, InputKind::Down(caps), 0));
    assert!(input(&mut state, InputKind::Down(other), 1));
    pump(&mut state);
    let first = job(&jobs); // 假 sender 在此挂起首批，输入线程仍可处理下一组物理边沿。
    assert!(input(&mut state, InputKind::Up(caps), 2));
    assert!(input(&mut state, InputKind::Up(other), 3));
    let motion = state.input_at(None, None, Some((200, 200)), 4);
    assert!(!state.queue_outcome(motion, None));
    assert_eq!(
        first.tags.iter().map(|tag| tag.kind).collect::<Vec<_>>(),
        vec![InputKind::Down(caps), InputKind::Down(other)]
    );
    ack(&acks, &first);
    pump(&mut state);
    let second = job(&jobs);
    assert_eq!(
        second.tags.iter().map(|tag| tag.kind).collect::<Vec<_>>(),
        vec![InputKind::Up(caps), InputKind::Up(other)]
    );
    ack(&acks, &second);
    pump(&mut state);
    assert!(!state.replay.busy());
}

#[test]
fn old_ack_cannot_clear_new_press_and_hold_action_waits_for_older_replay() {
    let (mut state, jobs, acks, events) = setup();
    let right = Button::Mouse(MouseButton::Right);
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 7,
        held: vec![],
        activation: Activation::Hold {
            button: right,
            duration_ms: 300,
        },
    }]));
    assert!(input(&mut state, InputKind::Down(right), 0));
    assert!(input(&mut state, InputKind::Up(right), 100));
    pump(&mut state);
    let old = job(&jobs);
    assert!(input(&mut state, InputKind::Down(right), 200));
    assert!(state.owned_press.contains(&right));
    state.advance_time_at(500);
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
    ack(&acks, &old);
    pump(&mut state);
    assert!(state.owned_press.contains(&right));
    assert!(events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { id: 7, .. })));
    assert!(input(&mut state, InputKind::Up(right), 501));
    assert!(!state.owned_press.contains(&right));
}

#[test]
fn stale_foreground_markers_are_cancelled_without_running_actions() {
    let (mut state, jobs, acks, events) = setup();
    let right = Button::Mouse(MouseButton::Right);
    state.replay.new_press(right);
    let kinds = vec![InputKind::Down(right), InputKind::Up(right)];
    let inputs = kinds
        .iter()
        .map(|kind| replay_input(*kind, &BTreeMap::new()))
        .collect();
    state
        .replay
        .enqueue(inputs, kinds, state.foreground, &BTreeMap::new())
        .unwrap();
    pump(&mut state);
    let first = job(&jobs);
    state.notify_action(BackendEvent::Triggered {
        id: 9,
        pointer: None,
        foreground: state.foreground as isize,
    });
    ack(&acks, &first);
    let effects = state.replay.pump(state.foreground.wrapping_add(1));
    state.apply_replay_effects(effects);
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
}

#[test]
fn paused_press_stays_owned_after_replay_and_cleanup_ack_until_physical_release() {
    let (mut state, jobs, acks, _) = setup();
    let caps = Button::Key(0x14);
    let other = Button::Key(0x51);
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 1,
        held: vec![caps],
        activation: Activation::Press(Button::Key(0x57)),
    }]));
    assert!(input(&mut state, InputKind::Down(caps), 0));
    assert!(input(&mut state, InputKind::Down(other), 1));
    pump(&mut state);
    let original = job(&jobs);
    state.command(BackendCommand::SetEnabled(false));
    assert!(state.failure_draining.contains(&caps));
    assert!(state.failure_draining.contains(&other));
    ack(&acks, &original);
    pump(&mut state);
    assert!(state.owned_press.contains(&caps));
    assert!(state.owned_press.contains(&other));
    let cleanup = job(&jobs);
    assert!(cleanup.cleanup);
    ack(&acks, &cleanup);
    pump(&mut state);
    assert!(!state.replay.busy());
    assert!(state.owned_press.contains(&caps));
    assert!(state.owned_press.contains(&other));
    assert!(input(&mut state, InputKind::Up(caps), 2));
    assert!(input(&mut state, InputKind::Up(other), 3));
    assert!(state.owned_press.is_empty());
    assert!(state.failure_draining.is_empty());
}

#[test]
fn drag_started_triggered_and_ended_wait_for_the_previous_replay_in_order() {
    let (mut state, jobs, acks, events) = setup();
    let right = Button::Mouse(MouseButton::Right);
    state.command(BackendCommand::SetBindings(vec![
        TriggerSpec {
            pointer_scope: Default::default(),
            wheel: Default::default(),
            keyboard: Default::default(),
            process_scope: Default::default(),
            conditions: Vec::new(),
            id: 1,
            held: vec![],
            activation: Activation::Hold {
                button: right,
                duration_ms: 300,
            },
        },
        TriggerSpec {
            pointer_scope: Default::default(),
            wheel: Default::default(),
            keyboard: Default::default(),
            process_scope: Default::default(),
            conditions: Vec::new(),
            id: 2,
            held: vec![],
            activation: Activation::Drag {
                button: right,
                min_distance_px: 18,
                max_start_ms: 180,
            },
        },
    ]));
    assert!(input(&mut state, InputKind::Down(right), 0));
    assert!(input(&mut state, InputKind::Up(right), 100));
    pump(&mut state);
    let previous = job(&jobs);
    assert!(input(&mut state, InputKind::Down(right), 200));
    let movement = state.input_at(None, None, Some((118, 100)), 210);
    assert!(!state.queue_outcome(movement, None));
    let release = state.input_at(Some(InputKind::Up(right)), None, Some((118, 100)), 220);
    assert!(state.queue_outcome(release, Some(InputKind::Up(right))));
    let presses: Vec<_> = events
        .try_iter()
        .filter_map(|event| match event {
            BackendEvent::PointerPressed { press, .. } => Some(press),
            BackendEvent::Triggered { .. } | BackendEvent::Drag { .. } => panic!("回放前不应派发"),
            _ => None,
        })
        .collect();
    assert_eq!(presses, [1, 2]);
    ack(&acks, &previous);
    pump(&mut state);
    let delivered: Vec<_> = events
        .try_iter()
        .filter_map(|event| match event {
            BackendEvent::Drag { event, press, .. } => Some(match event.phase {
                omnitrigger_core::DragPhase::Started => {
                    assert_eq!(press, presses[1]);
                    "start"
                }
                omnitrigger_core::DragPhase::Ended => "end",
                omnitrigger_core::DragPhase::Cancelled => "cancel",
            }),
            BackendEvent::Triggered { id: 2, .. } => Some("trigger"),
            _ => None,
        })
        .collect();
    assert_eq!(delivered, vec!["start", "trigger", "end"]);
    assert!(state.owned_press.is_empty());
}

#[test]
fn deferred_trigger_keeps_the_matching_pointer_instead_of_later_motion() {
    let (mut state, jobs, acks, events) = setup();
    let right = Button::Mouse(MouseButton::Right);
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 7,
        held: vec![],
        activation: Activation::Hold {
            button: right,
            duration_ms: 300,
        },
    }]));
    assert!(input(&mut state, InputKind::Down(right), 0));
    assert!(input(&mut state, InputKind::Up(right), 100));
    pump(&mut state);
    let previous = job(&jobs);
    assert!(input(&mut state, InputKind::Down(right), 200));
    state.advance_time_at(500);
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
    state.input_at(None, None, Some((700, -300)), 501);
    ack(&acks, &previous);
    pump(&mut state);
    assert!(events.try_iter().any(|event| matches!(
        event,
        BackendEvent::Triggered {
            id: 7,
            pointer: Some((100, 100)),
            ..
        }
    )));
    assert_eq!(state.pointer.load(), Some((700, -300)));
}

#[test]
fn topology_change_discards_old_deferred_triggers_before_the_previous_replay_ack() {
    let (mut state, jobs, acks, events) = setup();
    let right = Button::Mouse(MouseButton::Right);
    state
        .apply_screen_context(
            vec![omnitrigger_core::ScreenRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }],
            (100, 100),
            0,
        )
        .unwrap();
    state.command(BackendCommand::SetBindings(vec![TriggerSpec {
        pointer_scope: Default::default(),
        wheel: Default::default(),
        keyboard: Default::default(),
        process_scope: Default::default(),
        conditions: Vec::new(),
        id: 7,
        held: vec![],
        activation: Activation::Hold {
            button: right,
            duration_ms: 300,
        },
    }]));
    assert!(input(&mut state, InputKind::Down(right), 0));
    assert!(input(&mut state, InputKind::Up(right), 100));
    pump(&mut state);
    let previous = job(&jobs);
    assert!(input(&mut state, InputKind::Down(right), 200));
    state.advance_time_at(500);
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
    state
        .apply_screen_context(
            vec![omnitrigger_core::ScreenRect {
                left: -1920,
                top: 0,
                right: 1920,
                bottom: 1080,
            }],
            (-100, 100),
            501,
        )
        .unwrap();
    ack(&acks, &previous);
    pump(&mut state);
    assert!(!events
        .try_iter()
        .any(|event| matches!(event, BackendEvent::Triggered { .. })));
    assert!(input(&mut state, InputKind::Up(right), 502));
}
