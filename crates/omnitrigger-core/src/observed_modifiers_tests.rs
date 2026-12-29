use crate::InputKind::{Down, Up};
use crate::*;

const CTRL: Button = Button::Key(0x11);
const SHIFT: Button = Button::Key(0x10);
const LC: Button = Button::Key(0xa2);
const RC: Button = Button::Key(0xa3);
const LS: Button = Button::Key(0xa0);
const RS: Button = Button::Key(0xa1);
const Q: Button = Button::Key(0x51);
const C: Button = Button::Key(0x43);
const MOUSE: Button = Button::Mouse(MouseButton::Right);

fn rule(id: u64, held: &[Button]) -> TriggerSpec {
    TriggerSpec {
        id,
        held: held.to_vec(),
        activation: Activation::Press(Q),
        keyboard: KeyboardPolicy {
            matching: KeyboardMatching::ObservedModifiers,
            ..Default::default()
        },
        process_scope: Default::default(),
        pointer_scope: Default::default(),
        conditions: vec![],
        wheel: Default::default(),
    }
}

fn physical(engine: &mut Engine, kind: InputKind) -> Decision {
    engine.process(InputEvent {
        kind,
        injected: false,
    })
}

fn pass(engine: &mut Engine, events: &[InputKind]) {
    for &kind in events {
        assert_eq!(physical(engine, kind), Decision::default(), "{kind:?}");
    }
}

fn consume(engine: &mut Engine, kind: InputKind, triggered: &[u64]) {
    assert_eq!(
        physical(engine, kind),
        Decision {
            consume: true,
            triggered: triggered.to_vec(),
            ..Default::default()
        },
        "{kind:?}"
    );
}

#[test]
fn either_side_and_both_orders_consume_only_the_terminal_once_per_press() {
    for ctrl in [LC, RC] {
        for shift in [LS, RS] {
            for (a, b) in [(ctrl, shift), (shift, ctrl)] {
                let mut engine = Engine::new(vec![rule(1, &[CTRL, SHIFT])]).unwrap();
                pass(&mut engine, &[Down(a), Down(a), Down(b), Down(b)]);
                consume(&mut engine, Down(Q), &[1]);
                consume(&mut engine, Down(Q), &[]);
                consume(&mut engine, Up(Q), &[]);
                consume(&mut engine, Down(Q), &[1]);
                pass(&mut engine, &[Up(a), Up(b)]);
                consume(&mut engine, Down(Q), &[]);
                consume(&mut engine, Up(Q), &[]);
                pass(&mut engine, &[Down(Q), Up(Q)]);
            }
        }
    }
}

#[test]
fn exact_modifier_families_share_a_terminal_and_survive_one_side_releasing() {
    let mut engine = Engine::new(vec![
        rule(1, &[CTRL]),
        rule(2, &[SHIFT]),
        rule(3, &[SHIFT, CTRL]),
    ])
    .unwrap();
    for (changes, id) in [
        ([Down(LC), Down(RC)], 1),
        ([Down(LS), Down(RS)], 3),
        ([Up(RC), Up(LS)], 3),
        ([Up(LC), Down(RS)], 2),
    ] {
        pass(&mut engine, &changes);
        consume(&mut engine, Down(Q), &[id]);
        consume(&mut engine, Up(Q), &[]);
    }
    pass(&mut engine, &[Up(RS), Down(Q), Up(Q)]);
}

#[test]
fn ordinary_shortcuts_and_extra_inputs_pass_without_replay_or_late_hits() {
    let mut engine = Engine::new(vec![rule(1, &[CTRL, SHIFT])]).unwrap();
    pass(
        &mut engine,
        &[Down(LC), Down(C), Up(C), Down(Q), Down(LS), Down(Q), Up(Q)],
    );
    for extra in [C, Button::Key(0xa4), Button::Key(0x5b), MOUSE] {
        pass(
            &mut engine,
            &[Down(extra), Down(Q), Up(extra), Down(Q), Up(Q)],
        );
    }
    consume(&mut engine, Down(Q), &[1]);
    consume(&mut engine, Up(Q), &[]);
    pass(&mut engine, &[Down(C), Up(C), Up(LS), Up(LC)]);
}

#[test]
fn injected_events_cannot_complete_or_release_a_physical_hotkey() {
    let mut engine = Engine::new(vec![rule(1, &[CTRL, SHIFT])]).unwrap();
    let injected = |engine: &mut Engine, kind| {
        assert_eq!(
            engine.process(InputEvent {
                kind,
                injected: true
            }),
            Decision::default()
        );
    };
    pass(&mut engine, &[Down(LC)]);
    injected(&mut engine, Down(LS));
    pass(&mut engine, &[Down(Q), Up(Q), Down(LS)]);
    injected(&mut engine, Down(Q));
    injected(&mut engine, Up(LC));
    consume(&mut engine, Down(Q), &[1]);
    injected(&mut engine, Up(Q));
    consume(&mut engine, Down(Q), &[]);
    consume(&mut engine, Up(Q), &[]);
    pass(&mut engine, &[Up(LC), Up(LS)]);
}

#[test]
fn pause_and_reload_drain_only_an_already_consumed_terminal() {
    let mut engine = Engine::new(vec![rule(1, &[CTRL])]).unwrap();
    pass(&mut engine, &[Down(RC)]);
    consume(&mut engine, Down(Q), &[1]);
    assert_eq!(engine.set_enabled(false), Decision::default());
    assert_eq!(
        engine.replace_bindings(vec![rule(2, &[CTRL])]).unwrap(),
        Decision::default()
    );
    pass(&mut engine, &[Up(RC)]);
    consume(&mut engine, Down(Q), &[]);
    consume(&mut engine, Up(Q), &[]);
    pass(&mut engine, &[Down(LC), Down(Q)]);
    assert_eq!(engine.set_enabled(true), Decision::default());
    pass(&mut engine, &[Down(Q), Up(Q)]);
    consume(&mut engine, Down(Q), &[2]);
    consume(&mut engine, Up(Q), &[]);
    pass(&mut engine, &[Up(LC)]);
}

#[test]
fn unavailable_scoped_hotkey_leaves_q_to_the_app_without_firing_the_global_action() {
    let global = rule(1, &[CTRL, SHIFT]);
    let mut scoped = rule(2, &[SHIFT, CTRL]);
    scoped.process_scope.allow.push("editor.exe".into());
    let mut engine = Engine::new(vec![global.clone(), scoped.clone()]).unwrap();
    engine.set_foreground_process(Some("editor")).unwrap();
    pass(&mut engine, &[Down(RC), Down(LS)]);
    consume(&mut engine, Down(Q), &[2]);
    consume(&mut engine, Up(Q), &[]);
    engine
        .replace_with_fallback_policy(
            vec![global],
            ExcludedApplications::default(),
            FallbackPolicy {
                unavailable: vec![scoped],
                protected: [1].into(),
            },
        )
        .unwrap();
    pass(&mut engine, &[Down(Q), Down(Q), Up(Q), Up(LS), Up(RC)]);
    engine.set_foreground_process(Some("reader")).unwrap();
    pass(&mut engine, &[Down(CTRL), Down(SHIFT)]);
    consume(&mut engine, Down(Q), &[1]);
    consume(&mut engine, Up(Q), &[]);
    pass(&mut engine, &[Up(CTRL), Up(SHIFT)]);
}

#[test]
fn invalid_modifier_sets_terminals_and_repeat_are_rejected() {
    let invalid = |spec| {
        assert!(matches!(
            Engine::new(vec![spec]),
            Err(RegistrationError::InvalidObservedModifiers { id: 1 })
        ))
    };
    for held in [
        vec![],
        vec![LC],
        vec![RS],
        vec![CTRL, C],
        vec![Button::Key(0x12)],
        vec![MOUSE],
    ] {
        invalid(rule(1, &held));
    }
    for activation in [
        Activation::Press(LC),
        Activation::Press(Button::Key(0x5c)),
        Activation::Press(MOUSE),
        Activation::Hold {
            button: Q,
            duration_ms: 100,
        },
        Activation::Wheel(WheelDirection::Up),
    ] {
        invalid(TriggerSpec {
            activation,
            ..rule(1, &[CTRL])
        });
    }
    let mut repeat = rule(1, &[SHIFT]);
    repeat.keyboard.repeat = true;
    invalid(repeat);
    assert!(matches!(
        Engine::new(vec![rule(1, &[SHIFT, SHIFT])]),
        Err(RegistrationError::DuplicateHeld { id: 1 })
    ));
    assert!(matches!(
        Engine::new(vec![rule(1, &[CTRL, SHIFT]), rule(2, &[SHIFT, CTRL])]),
        Err(RegistrationError::DuplicateTrigger { .. })
    ));
}

#[test]
fn mouse_observation_can_share_modifiers_but_overlapping_capture_cannot() {
    let mut observed = rule(1, &[CTRL, SHIFT]);
    observed.process_scope.allow = vec!["editor".into()];
    let mut mouse = rule(2, &[CTRL]);
    mouse.activation = Activation::Press(MOUSE);
    mouse.keyboard.matching = KeyboardMatching::MouseExact {
        priority: 0,
        pointer_scope_priority: true,
    };
    let mut engine = Engine::new(vec![observed.clone(), mouse]).unwrap();
    engine.set_foreground_process(Some("editor.exe")).unwrap();
    pass(&mut engine, &[Down(RC)]);
    consume(&mut engine, Down(MOUSE), &[2]);
    consume(&mut engine, Up(MOUSE), &[]);
    pass(&mut engine, &[Down(LS)]);
    consume(&mut engine, Down(Q), &[1]);
    consume(&mut engine, Up(Q), &[]);
    pass(&mut engine, &[Up(LS), Up(RC)]);

    for (held, terminal) in [(vec![RC], C), (vec![], LS)] {
        let mut capture = rule(3, &held);
        capture.activation = Activation::Press(terminal);
        capture.keyboard = KeyboardPolicy::default();
        assert!(matches!(
            Engine::new(vec![observed.clone(), capture.clone()]),
            Err(RegistrationError::ConflictingModifierDelivery { .. })
        ));
        capture.process_scope.allow = vec!["reader".into()];
        assert!(Engine::new(vec![observed.clone(), capture]).is_ok());
    }
}

#[test]
fn retained_prefix_can_capture_ctrl_even_outside_its_action_scope() {
    let mut observed = rule(1, &[CTRL, SHIFT]);
    observed.process_scope.allow = vec!["editor".into()];
    let mut retained = rule(2, &[LC]);
    retained.activation = Activation::Press(C);
    retained.process_scope.allow = vec!["reader".into()];
    retained.keyboard = KeyboardPolicy {
        matching: KeyboardMatching::Captured { priority: 0 },
        restore_on_tap: true,
        retained_prefix: Some(Box::new(RetainedPrefix {
            key: LC,
            capture_scope: Default::default(),
            quiet_ms: 50,
            fast_ms: 50,
            block_with_primary_mouse: false,
        })),
        ..Default::default()
    };
    for pair in [
        vec![retained.clone(), observed.clone()],
        vec![observed.clone(), retained.clone()],
    ] {
        assert!(matches!(
            Engine::new(pair),
            Err(RegistrationError::ConflictingPrefixPolicy { button: LC, .. })
        ));
    }
    retained
        .keyboard
        .retained_prefix
        .as_mut()
        .unwrap()
        .capture_scope
        .allow = vec!["reader".into()];
    assert!(Engine::new(vec![retained, observed]).is_ok());
}
