use crate::*;
use InputKind::{Down, Up};

const CAPS: Button = Button::Key(20);
const E: Button = Button::Key(69);
const RIGHT: Button = Button::Mouse(MouseButton::Right);

fn rule(id: u64, held: &[Button], activation: Activation) -> TriggerSpec {
    TriggerSpec {
        id,
        held: held.to_vec(),
        activation,
        keyboard: Default::default(),
        wheel: Default::default(),
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: Default::default(),
    }
}

fn specific(base: &TriggerSpec) -> TriggerSpec {
    let mut specific = base.clone();
    specific.id = 9;
    specific.process_scope.allow.push("Chrome.EXE".into());
    specific
}

fn guarded(rules: Vec<TriggerSpec>, unavailable: TriggerSpec, protected: &[u64]) -> Engine {
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(
            rules,
            ExcludedApplications::default(),
            FallbackPolicy {
                unavailable: vec![unavailable],
                protected: protected.iter().copied().collect(),
            },
        )
        .unwrap();
    engine
}

fn input(engine: &mut Engine, kind: InputKind) -> Decision {
    engine.process(InputEvent {
        kind,
        injected: false,
    })
}

fn pass(engine: &mut Engine, sequence: &[InputKind]) {
    for &kind in sequence {
        assert_eq!(input(engine, kind), Decision::default(), "{kind:?}");
    }
}

#[test]
fn unavailable_override_leaves_the_whole_chord_to_the_app_including_repeats() {
    let mut global = rule(1, &[CAPS], Activation::Press(E));
    let unavailable = specific(&global);
    global.keyboard.repeat = true;
    let mut engine = guarded(vec![global.clone()], unavailable, &[1]);
    assert!(engine.needs_process_context());
    for process in [None, Some("chrome")] {
        engine.set_foreground_process(process).unwrap();
        pass(
            &mut engine,
            &[Down(CAPS), Down(E), Down(E), Up(E), Up(CAPS)],
        );
    }
    engine.set_foreground_process(Some("editor")).unwrap();
    assert!(input(&mut engine, Down(CAPS)).consume);
    assert_eq!(input(&mut engine, Down(E)).triggered, [1]);
    let injected = InputEvent {
        kind: Up(E),
        injected: true,
    };
    assert_eq!(engine.process(injected), Decision::default());
    assert_eq!(input(&mut engine, Down(E)).triggered, [1]);
    // 下发新配置不会把同一按压的重复和释放当成新输入。
    engine.replace_bindings(vec![global]).unwrap();
    let repeat = input(&mut engine, Down(E));
    assert!(repeat.consume && repeat.triggered.is_empty());
    assert!(input(&mut engine, Up(E)).consume);
    assert!(input(&mut engine, Up(CAPS)).consume);
}

#[test]
fn a_shared_prefix_replays_on_a_blocked_terminal_and_keeps_other_shortcuts() {
    let other = Button::Key(75);
    let global = rule(1, &[CAPS], Activation::Press(E));
    let unavailable = specific(&global);
    let sibling = rule(2, &[CAPS], Activation::Press(other));
    let mut engine = guarded(vec![global, sibling], unavailable, &[1, 2]);
    engine.set_foreground_process(Some("chrome")).unwrap();
    assert!(input(&mut engine, Down(CAPS)).consume);
    assert_eq!(
        input(&mut engine, Down(E)),
        Decision {
            replay: vec![Down(CAPS)],
            ..Default::default()
        }
    );
    pass(&mut engine, &[Down(E), Up(E), Up(CAPS)]);
    assert!(input(&mut engine, Down(CAPS)).consume);
    assert_eq!(input(&mut engine, Down(other)).triggered, [2]);
    assert!(input(&mut engine, Up(other)).consume);
    assert!(input(&mut engine, Up(CAPS)).consume);
}

#[test]
fn a_more_specific_captured_rule_blocks_even_with_a_later_declared_priority() {
    let mut global = rule(1, &[CAPS], Activation::Press(E));
    global.keyboard.dedicated_prefix = Some(CAPS);
    global.keyboard.matching = KeyboardMatching::Captured { priority: 1 };
    let mut unavailable = specific(&global);
    unavailable.keyboard.matching = KeyboardMatching::Captured { priority: 20 };
    let mut engine = guarded(vec![global.clone()], unavailable.clone(), &[1]);
    engine.set_foreground_process(Some("chrome")).unwrap();
    pass(&mut engine, &[Down(CAPS), Down(E), Up(E), Up(CAPS)]);

    // 未指定保护的正常绑定不因同一专属动作不可用而失效。
    let mut normal = guarded(vec![global], unavailable, &[]);
    normal.set_foreground_process(Some("chrome")).unwrap();
    assert!(input(&mut normal, Down(CAPS)).consume);
    assert_eq!(input(&mut normal, Down(E)).triggered, [1]);
}

#[test]
fn pointer_and_foreground_and_region_must_all_match_before_blocking() {
    let side = Button::Mouse(MouseButton::X1);
    let global = rule(1, &[], Activation::Press(side));
    let mut unavailable = specific(&global);
    unavailable.pointer_scope.allow.push("reader".into());
    unavailable
        .conditions
        .push(TriggerCondition::PointerRegion(PointerRegion::ScreenEdge {
            edge: ScreenEdge::Left,
            thickness_px: 8,
        }));
    let mut engine = guarded(vec![global], unavailable, &[1]);
    assert!(engine.needs_pointer_context() && engine.needs_process_context());
    engine
        .set_screens(vec![ScreenRect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        }])
        .unwrap();
    for (process, pointer, x, blocked) in [
        ("chrome", None, 7, true),
        ("chrome", Some("READER.exe"), 7, true),
        ("chrome", Some("reader"), 8, false),
        ("chrome", Some("other"), 7, false),
        ("editor", Some("reader"), 7, false),
    ] {
        engine.set_foreground_process(Some(process)).unwrap();
        engine
            .set_pointer_context(pointer, WindowRole::Application)
            .unwrap();
        engine.pointer_moved((x, 200), 0);
        if blocked {
            pass(&mut engine, &[Down(side), Up(side)]);
        } else {
            assert_eq!(input(&mut engine, Down(side)).triggered, [1]);
            assert!(input(&mut engine, Up(side)).consume);
        }
    }
}

#[test]
fn entering_a_blocked_pointer_scope_returns_the_unfinished_global_wheel_notch() {
    let global = rule(1, &[], Activation::Wheel(WheelDirection::Up));
    let mut unavailable = rule(9, &[], global.activation);
    unavailable.pointer_scope.allow.push("editor".into());
    let mut engine = guarded(vec![global], unavailable, &[1]);
    let half = InputKind::Wheel {
        axis: Axis::Vertical,
        delta: 60,
    };
    let pointer = |engine: &mut Engine, name| {
        engine
            .set_pointer_context(Some(name), WindowRole::Application)
            .unwrap()
    };
    pointer(&mut engine, "other");
    let first = input(&mut engine, half);
    assert!(first.consume && first.triggered.is_empty());
    assert_eq!(pointer(&mut engine, "editor").replay, [half]);
    pass(&mut engine, &[half, half]);
    pointer(&mut engine, "other");
    assert!(input(&mut engine, half).triggered.is_empty());
    assert_eq!(input(&mut engine, half).triggered, [1]);
}

#[test]
fn a_desktop_override_keeps_explorer_windows_distinct_and_respects_exclusions() {
    let global = rule(1, &[], Activation::Press(E));
    let mut desktop = rule(9, &[], Activation::Press(E));
    desktop.process_scope.identity = ProcessIdentity::ShellContext;
    desktop.process_scope.allow.push("desktop".into());
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(
            vec![global],
            ExcludedApplications::new(vec!["editor".into()]).unwrap(),
            FallbackPolicy {
                unavailable: vec![desktop],
                protected: [1].into(),
            },
        )
        .unwrap();
    assert!(engine.needs_shell_context());
    for (name, role) in [
        ("explorer", WindowRole::Unknown),
        ("explorer", WindowRole::Desktop),
        ("editor", WindowRole::Application),
    ] {
        engine.set_foreground_context(Some(name), role).unwrap();
        pass(&mut engine, &[Down(E), Up(E)]);
    }
    engine
        .set_foreground_context(Some("explorer"), WindowRole::Application)
        .unwrap();
    assert_eq!(input(&mut engine, Down(E)).triggered, [1]);
}

#[test]
fn only_the_matching_gesture_is_blocked() {
    let gesture = |id, direction| {
        rule(
            id,
            &[],
            Activation::Gesture {
                button: RIGHT,
                shape: GestureShape::from_directions(&[direction]).unwrap(),
            },
        )
    };
    let right = gesture(1, GestureDirection::Right);
    let left = gesture(2, GestureDirection::Left);
    let unavailable = specific(&right);
    let mut engine = guarded(vec![right, left], unavailable, &[1, 2]);
    for (process, x, hit) in [
        ("chrome", 100, None),
        ("chrome", -100, Some(2u64)),
        ("editor", 100, Some(1)),
    ] {
        engine.set_foreground_process(Some(process)).unwrap();
        engine.pointer_moved((0, 0), 0);
        assert!(input(&mut engine, Down(RIGHT)).consume);
        engine.pointer_moved((x, 0), 0);
        let release = input(&mut engine, Up(RIGHT));
        assert_eq!(release.triggered.as_slice(), hit.as_slice());
        assert!(engine.take_gesture_choice().is_none());
    }
}

#[test]
fn unavailable_v_does_not_shadow_a_distinct_round_u_on_the_same_button() {
    let sharp = [(0, 0), (30, 100), (60, 0)];
    let round = [
        (0, 0),
        (2, 38),
        (6, 71),
        (12, 92),
        (20, 100),
        (28, 92),
        (34, 71),
        (38, 38),
        (40, 0),
    ];
    let gesture = |id, points: &[(i32, i32)]| {
        rule(
            id,
            &[],
            Activation::Gesture {
                button: RIGHT,
                shape: GestureShape::from_polyline(points).unwrap(),
            },
        )
    };
    let v = gesture(1, &sharp);
    let u = gesture(2, &round);
    let unavailable = specific(&v);
    assert!(unavailable.shadows_fallback(&v));
    assert!(!unavailable.shadows_fallback(&u));
    let mut engine = guarded(vec![v, u], unavailable, &[1, 2]);
    for (process, points, hit) in [
        ("chrome", &sharp[..], None),
        ("chrome", &round[..], Some(2)),
        ("editor", &sharp[..], Some(1)),
    ] {
        engine.set_foreground_process(Some(process)).unwrap();
        engine.pointer_moved(points[0], 0);
        assert!(input(&mut engine, Down(RIGHT)).consume);
        for &point in &points[1..] {
            assert_eq!(engine.pointer_moved(point, 0), Decision::default());
        }
        let up = input(&mut engine, Up(RIGHT));
        assert!(up.consume && up.replay.is_empty());
        assert_eq!(up.triggered.as_slice(), hit.as_slice());
        assert!(engine.take_gesture_choice().is_none());
    }
}

#[test]
fn a_blocked_complete_stroke_does_not_retry_as_the_shorter_gesture() {
    let full = [(0, 0), (8, 14), (16, 0), (16, 4)];
    let gesture = |id, points: &[(i32, i32)]| {
        rule(
            id,
            &[],
            Activation::Gesture {
                button: RIGHT,
                shape: GestureShape::from_polyline(points).unwrap(),
            },
        )
    };
    let tail = gesture(1, &full);
    let plain = gesture(2, &[(0, 0), (50, 100), (100, 0)]);
    let unavailable = specific(&tail);
    let mut engine = guarded(vec![tail, plain], unavailable, &[1, 2]);
    for (process, points, hit) in [
        ("chrome", &full[..], None),
        ("chrome", &full[..3], Some(2)),
        ("editor", &full[..], Some(1)),
    ] {
        engine.set_foreground_process(Some(process)).unwrap();
        engine.pointer_moved(points[0], 0);
        assert!(input(&mut engine, Down(RIGHT)).consume);
        for &point in &points[1..] {
            assert_eq!(engine.pointer_moved(point, 0), Decision::default());
        }
        let up = input(&mut engine, Up(RIGHT));
        assert!(up.consume && up.replay.is_empty());
        assert_eq!(up.triggered.as_slice(), hit.as_slice());
        assert!(engine.take_gesture_choice().is_none());
    }
}

#[test]
fn protected_complete_gesture_prevents_an_ambiguous_retry_from_becoming_a_launcher() {
    for full in [
        &[(0, 0), (8, 14), (16, 0), (16, 4)][..],
        &[(0, 4), (0, 0), (8, 14), (16, 0)],
        &[(0, 3), (0, 2), (0, 1), (0, 0), (8, 14), (16, 0)],
    ] {
        check_protected_correction(full);
    }
}

fn check_protected_correction(full: &[(i32, i32)]) {
    let gesture = |id, points: &[(i32, i32)]| {
        rule(
            id,
            &[],
            Activation::Gesture {
                button: RIGHT,
                shape: GestureShape::from_polyline(points).unwrap(),
            },
        )
    };
    let unavailable = specific(&gesture(3, full));
    let left = gesture(1, &[(0, 0), (40, 100), (100, 0)]);
    let right = gesture(2, &[(0, 0), (60, 100), (100, 0)]);
    let mut engine = guarded(vec![left, right], unavailable, &[1]);
    for process in ["chrome", "editor"] {
        engine.set_foreground_process(Some(process)).unwrap();
        engine.pointer_moved(full[0], 0);
        assert!(input(&mut engine, Down(RIGHT)).consume);
        for &pt in &full[1..] {
            assert_eq!(engine.pointer_moved(pt, 0), Decision::default());
        }
        let up = input(&mut engine, Up(RIGHT));
        assert!(up.consume && up.replay.is_empty() && up.triggered.is_empty());
        let choice = engine.take_gesture_choice();
        if process == "chrome" {
            assert!(choice.is_none());
        } else {
            let mut ids: Vec<_> = choice.unwrap().candidates().map(|(id, _)| id).collect();
            ids.sort_unstable();
            assert_eq!(ids, [1, 2]);
        }
    }
}

#[test]
fn a_blocked_gesture_does_not_retarget_a_weaker_match() {
    let shape = |y| GestureShape::from_polyline(&[(0, 0), (100, y)]).unwrap();
    let straight = shape(0);
    let tilted = shape(30);
    assert!((GESTURE_ACCEPT..GESTURE_DUPLICATE).contains(&straight.similarity(&tilted)));
    let gesture = |id, shape| {
        rule(
            id,
            &[],
            Activation::Gesture {
                button: RIGHT,
                shape,
            },
        )
    };
    let blocked = gesture(1, straight);
    let unavailable = specific(&blocked);
    // 只有水平模板有同形专属项。移除它会让略斜的模板错误地接管水平手势。
    let mut engine = guarded(vec![gesture(2, tilted), blocked], unavailable, &[1]);
    for (process, y, hit) in [
        ("chrome", 0, None),
        ("chrome", 30, Some(2u64)),
        ("editor", 0, Some(1)),
    ] {
        engine.set_foreground_process(Some(process)).unwrap();
        engine.pointer_moved((0, 0), 0);
        assert!(input(&mut engine, Down(RIGHT)).consume);
        engine.pointer_moved((100, y), 0);
        let release = input(&mut engine, Up(RIGHT));
        assert_eq!(release.triggered.as_slice(), hit.as_slice());
        assert!(engine.take_gesture_choice().is_none());
    }
}

#[test]
fn validating_a_mouse_leader_does_not_strip_a_second_exe_suffix() {
    let mut owner = rule(2, &[CAPS], Activation::Press(Button::Key(71)));
    owner.keyboard.dedicated_prefix = Some(CAPS);
    owner.keyboard.matching = KeyboardMatching::Captured { priority: 0 };
    let mut mouse = rule(3, &[CAPS], Activation::Press(RIGHT));
    mouse.keyboard.matching = KeyboardMatching::MouseCapturedLeader {
        priority: 1,
        pointer_scope_priority: false,
    };
    let mut global = rule(1, &[], Activation::Press(E));
    global.process_scope.deny.push("demo.exe.exe".into());
    let unavailable = specific(&global);
    let mut engine = guarded(vec![owner, mouse, global], unavailable, &[1]);
    for name in ["chrome.exe", "demo.exe.exe"] {
        engine.set_foreground_process(Some(name)).unwrap();
        pass(&mut engine, &[Down(E), Up(E)]);
    }
    engine.set_foreground_process(Some("demo.exe")).unwrap();
    assert_eq!(input(&mut engine, Down(E)).triggered, [1]);
}

#[test]
fn invalid_policy_is_atomic_and_plain_reload_removes_the_guard() {
    let global = rule(1, &[], Activation::Press(E));
    let mut engine = guarded(vec![global.clone()], specific(&global), &[1]);
    engine.set_foreground_process(Some("chrome")).unwrap();
    let mut invalid = specific(&global);
    invalid.id = global.id;
    assert!(matches!(
        engine.replace_with_fallback_policy(
            vec![global.clone()],
            Default::default(),
            FallbackPolicy {
                unavailable: vec![invalid],
                protected: [1].into()
            },
        ),
        Err(RegistrationError::DuplicateId { id: 1 })
    ));
    pass(&mut engine, &[Down(E), Up(E)]);
    engine.replace_bindings(vec![global]).unwrap();
    assert!(!engine.needs_process_context());
    assert_eq!(input(&mut engine, Down(E)).triggered, [1]);
}
