use super::*;
use crate::{
    eaclip::Verb, execution::CommandAction, external_action::ExternalAction,
    plugins::PluginActionRef,
};
use omnitrigger_core::{
    Activation, Button, Decision, Engine, GestureDirection, GestureShape, InputEvent, InputKind,
    MouseButton,
};

const CAPS: Button = Button::Key(0x14);
const M: Button = Button::Key(0x4d);
const RUN_ACTION: &str = "quicker:runaction:00000000-0000-0000-0000-000000000001";

fn pair(verb: Verb) -> [Binding; 2] {
    let mut legacy = settings::defaults().remove(0);
    legacy.enabled = true;
    legacy.context = Default::default();
    legacy.spec = TriggerSpec {
        id: 1,
        activation: Activation::Press(M),
        held: vec![CAPS],
        conditions: vec![],
        keyboard: Default::default(),
        wheel: Default::default(),
        process_scope: Default::default(),
        pointer_scope: Default::default(),
    };
    legacy.action = ActionSpec::Command(CommandAction {
        program: if cfg!(windows) {
            r"C:\Synthetic\QuickerStarter.exe"
        } else {
            "/synthetic/QuickerStarter.exe"
        }
        .into(),
        args: vec![RUN_ACTION.into()],
        working_directory: None,
    });
    let mut direct = legacy.clone();
    direct.spec.id = 2;
    direct.spec.process_scope.allow = vec!["CHROME.EXE".into()];
    direct.action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
    [legacy, direct]
}

fn input(engine: &mut Engine, kind: InputKind) -> Decision {
    engine.process(InputEvent {
        kind,
        injected: false,
    })
}

fn chord(engine: &mut Engine, process: &str) -> Vec<u64> {
    engine.set_foreground_process(Some(process)).unwrap();
    input(engine, InputKind::Down(CAPS));
    let result = input(engine, InputKind::Down(M)).triggered;
    input(engine, InputKind::Up(M));
    input(engine, InputKind::Up(CAPS));
    result
}

fn register(specs: Vec<TriggerSpec>, policy: FallbackPolicy) -> Engine {
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(specs, Default::default(), policy)
        .unwrap();
    engine
}

impl crate::Workspace {
    // 独立隐藏窗口在内存中经历更新、更新失败和重新就绪。这里只送合成事件给纯引擎。
    pub(crate) fn check_listener_fallback(&self, ready: bool) {
        for verb in [Verb::ClipToggle, Verb::FileMenu] {
            let bindings = pair(verb);
            let (specs, policy) =
                listener_specs(&bindings, |a| self.action_available(a), &HashMap::new());
            let mut engine = register(specs, policy);
            assert_eq!(
                chord(&mut engine, "chrome"),
                if ready { vec![2] } else { vec![] }
            );
            assert_eq!(chord(&mut engine, "notepad"), [1]);
        }
    }
}

#[test]
fn temporary_loss_of_a_plugin_cannot_turn_a_scoped_chord_into_a_launcher() {
    let [mut fallback, direct] = pair(Verb::FileMenu);
    let ActionSpec::Command(command) = fallback.action else {
        unreachable!()
    };
    fallback.action = ActionSpec::External(ExternalAction {
        provider: "Quicker".into(),
        command,
        disabled_reason: None,
    });
    let mut probe = fallback.clone();
    probe.spec.id = 3;
    probe.spec.activation = Activation::Press(Button::Key(0x43));
    probe.action = ActionSpec::Notification;
    let all = [fallback, direct, probe];
    let available = |a: &ActionSpec| !matches!(a, ActionSpec::Plugin(_));
    // 原先只移除专属项即可复现误触。
    let mut previous = Engine::new(vec![all[0].spec.clone()]).unwrap();
    assert_eq!(chord(&mut previous, "Chrome"), [1]);
    for previews in [HashMap::new(), HashMap::from([(u64::MAX, 3)])] {
        let (specs, policy) = listener_specs(&all, available, &previews);
        assert_eq!(
            specs.iter().map(|s| s.id).collect::<Vec<_>>(),
            [1, if previews.is_empty() { 3 } else { u64::MAX }]
        );
        assert_eq!(policy.unavailable, [all[1].spec.clone()]);
        let mut engine = register(specs, policy);
        assert!(chord(&mut engine, "Chrome").is_empty());
        assert_eq!(chord(&mut engine, "Code.exe"), [1]);
    }
    for probe in [1, 2] {
        let (specs, policy) = listener_specs(&all, available, &HashMap::from([(u64::MAX, probe)]));
        let mut engine = register(specs, policy);
        // 全局旧入口本身是试按对象时，也只是临时编号，不会执行外部动作。
        assert_eq!(chord(&mut engine, "chrome.exe"), [u64::MAX]);
    }
}

#[test]
fn scoped_eaclip_chords_guard_direct_launches_regardless_of_arguments() {
    for verb in [Verb::FileMenu, Verb::ClipToggle] {
        for (program, args) in [
            ("QuickerStarter.exe", vec![format!("{RUN_ACTION}?text")]),
            ("QuickerStarter.exe", vec![RUN_ACTION.into(), "x".into()]),
            ("QuickerStarter.exe", vec!["custom".into()]),
            ("QuickerStarter.exe", vec![]),
            ("Quicker.exe", vec![]),
        ] {
            let mut bindings = pair(verb);
            let ActionSpec::Command(command) = &mut bindings[0].action else {
                unreachable!()
            };
            command.program = command.program.replace("QuickerStarter.exe", program);
            command.args = args;
            for (enabled, ready, expected) in [
                (true, false, vec![]),
                (true, true, vec![2]),
                (false, false, vec![1]),
            ] {
                bindings[1].enabled = enabled;
                let (specs, policy) = listener_specs(
                    &bindings,
                    |a| ready || !matches!(a, ActionSpec::Plugin(_)),
                    &HashMap::new(),
                );
                let mut engine = register(specs, policy);
                assert_eq!(
                    chord(&mut engine, "chrome"),
                    expected,
                    "{verb:?} {:?}",
                    bindings[0].action
                );
                assert_eq!(chord(&mut engine, "notepad"), [1]);
            }
        }
    }
}

#[test]
fn only_an_enabled_direct_override_protects_the_declared_launcher() {
    let [mut old, mut direct] = pair(Verb::ClipToggle);
    let available = |a: &ActionSpec| !matches!(a, ActionSpec::Plugin(_));
    for case in 0..4 {
        match case {
            0 => direct.enabled = false,
            1 => {
                direct.enabled = true;
                direct.spec.activation = Activation::Press(Button::Key(0x43));
            }
            2 => {
                direct.spec.activation = Activation::Press(M);
                old.action = ActionSpec::Notification;
            }
            _ => {
                old = pair(Verb::ClipToggle)[0].clone();
                direct.action = ActionSpec::ShowPanel;
            }
        }
        let (specs, policy) = listener_specs(
            &[old.clone(), direct.clone()],
            |a| available(a) && !matches!(a, ActionSpec::ShowPanel),
            &HashMap::new(),
        );
        assert!(policy.unavailable.is_empty() && policy.protected.is_empty());
        assert_eq!(chord(&mut register(specs, policy), "chrome"), [1]);
    }
    let bindings = pair(Verb::ClipToggle);
    let (specs, policy) = listener_specs(&bindings[1..], available, &HashMap::new());
    assert!(specs.is_empty() && policy.unavailable.is_empty());
}

#[test]
fn release_retry_cannot_redirect_a_missing_scoped_gesture_to_a_legacy_launcher() {
    let [mut legacy, mut direct] = pair(Verb::ClipToggle);
    let button = Button::Mouse(MouseButton::Middle);
    let full = [(0, 0), (8, 14), (16, 0), (16, 4)];
    let gesture = |points: &[(i32, i32)]| Activation::Gesture {
        button,
        shape: GestureShape::from_polyline(points).unwrap(),
    };
    legacy.spec.held.clear();
    direct.spec.held.clear();
    legacy.spec.activation = gesture(&[(0, 0), (50, 100), (100, 0)]);
    direct.spec.activation = gesture(&full);
    assert!(!shadows_quicker(&direct, &legacy));
    let bindings = [legacy, direct];
    for (available, process, points, expected) in [
        (false, "chrome", &full[..], None),
        (true, "chrome", &full[..], Some(2)),
        (false, "chrome", &full[..3], Some(1)),
        (false, "editor", &full[..], Some(1)),
    ] {
        let (specs, policy) = listener_specs(
            &bindings,
            |a| available || !matches!(a, ActionSpec::Plugin(_)),
            &HashMap::new(),
        );
        let mut engine = register(specs, policy);
        engine.set_foreground_process(Some(process)).unwrap();
        engine.pointer_moved(points[0], 0);
        assert!(input(&mut engine, InputKind::Down(button)).consume);
        for &point in &points[1..] {
            assert_eq!(engine.pointer_moved(point, 0), Decision::default());
        }
        let up = input(&mut engine, InputKind::Up(button));
        assert!(up.consume && up.replay.is_empty());
        assert_eq!(up.triggered.as_slice(), expected.as_slice());
        assert!(engine.take_gesture_choice().is_none());
    }
}

#[test]
fn same_shape_gesture_uses_the_same_policy_as_the_keyboard() {
    let mut gestures = pair(Verb::ClipToggle);
    assert_blocked_gesture(gestures.clone());
    let ActionSpec::Command(command) = &mut gestures[0].action else {
        unreachable!()
    };
    command.args[0].push_str("?text");
    assert_blocked_gesture(gestures);
}

fn assert_blocked_gesture(mut gestures: [Binding; 2]) {
    let button = Button::Mouse(MouseButton::Right);
    for b in &mut gestures {
        b.spec.held.clear();
        b.spec.activation = Activation::Gesture {
            button,
            shape: GestureShape::from_directions(&[GestureDirection::Right]).unwrap(),
        };
    }
    let (specs, policy) = listener_specs(
        &gestures,
        |a| !matches!(a, ActionSpec::Plugin(_)),
        &HashMap::new(),
    );
    let mut engine = register(specs, policy);
    engine.set_foreground_process(Some("chrome")).unwrap();
    engine.pointer_moved((0, 0), 0);
    assert_eq!(
        input(&mut engine, InputKind::Down(button)),
        Decision::default()
    );
    engine.pointer_moved((110, 0), 20);
    assert_eq!(
        input(&mut engine, InputKind::Up(button)),
        Decision::default()
    );
    assert!(engine.take_gesture_choice().is_none());
}
