use super::*;
use crate::{
    app_sets::AppSets,
    event_bridge::UiWake,
    execution::CommandAction,
    external_action::ExternalAction,
    plugins::PluginActionRef,
    radial_wheel::{RadialWheel, WheelRequest},
    wheel_scenes::{resolve_for_target, TargetContext},
    wheels::{WheelDefinition, WheelPosition, WheelSlot, Wheels},
};

fn launcher() -> ExternalAction {
    ExternalAction {
        provider: "Quicker".into(),
        command: CommandAction {
            program: if cfg!(windows) {
                r"C:\private\QuickerStarter.exe"
            } else {
                "/private/QuickerStarter.exe"
            }
            .into(),
            args: vec!["quicker:runaction:12345678-1234-4abc-8def-0123456789ab".into()],
            working_directory: None,
        },
        disabled_reason: None,
    }
}

fn direct(verb: Verb) -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
}

fn slot(action: ActionSpec) -> WheelSlot {
    WheelSlot {
        label: "剪贴板".into(),
        action,
        position: None,
        scene: None,
    }
}

#[test]
fn launcher_identity_is_visible_even_when_the_slot_cannot_be_converted() {
    let call = launcher();
    for (name, expected) in [
        ("剪贴板", Some(Verb::ClipToggle)),
        ("文件菜单", Some(Verb::FileMenu)),
        ("剪贴板历史", None),
        ("剪贴板 ", None),
    ] {
        let mut entry = slot(ActionSpec::External(call.clone()));
        entry.label = name.into();
        assert_eq!(legacy_wheel::quicker_history(&entry), expected);
        assert_eq!(label(&entry.action, false), "Quicker");
    }
    let mut custom = call.clone();
    custom.command.args.push("private".into());
    let mut disabled = call.clone();
    disabled.disabled_reason = Some("private".into());
    let mut changed = call.clone();
    changed.command.working_directory = Some("private".into());
    for action in [custom, disabled, changed] {
        let entry = slot(ActionSpec::External(action));
        assert_eq!(legacy_wheel::recognize(&entry), None);
        assert_eq!(label(&entry.action, false), "Quicker");
    }
    let mut spoof = call;
    spoof.command.program.push_str(".private");
    assert_eq!(label(&ActionSpec::External(spoof), false), "外部动作");
    let mut reference = PluginActionRef::eaclip(Verb::ClipToggle);
    reference
        .parameters
        .insert("private".into(), "private".into());
    assert_eq!(label(&ActionSpec::Plugin(reference), false), "插件");
    assert_eq!(label(&direct(Verb::ClipToggle), true), "本档历史");
    assert_eq!(label(&direct(Verb::SearchToggle), true), "本档历史");
    assert_eq!(label(&direct(Verb::ClipShow), false), "EaClip");
    assert_eq!(label(&direct(Verb::FileMenu), false), "EaClip");
    let package = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
        package_id: "examples.n10-rust".into(),
        action_id: "toggle".into(),
        action_version: 1,
        input: serde_json::json!({"dataRoot":"private"}),
    });
    assert_eq!(label(&package, false), "旧动作包");
}

#[test]
fn a_same_named_scene_winner_reports_its_own_source() {
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "chrome": {"process_scope":{"allow":["chrome"]}}
        }))
        .unwrap(),
        &AppSets::new(),
    )
    .unwrap();
    let mut wheel = Wheels::default().wheels.remove(0);
    let mut common = slot(direct(Verb::ClipToggle));
    common.position = Some(WheelPosition {
        ring: 0,
        sector: 1,
        sectors: 8,
        half_step: false,
    });
    let mut overlay = slot(ActionSpec::External(launcher()));
    overlay.position = common.position;
    overlay.scene = Some("chrome".into());
    wheel.slots = vec![common, overlay];
    wheel.app_overrides.clear();
    crate::wheel_scenes::check_wheel(&wheel, &scenes).unwrap();
    for (process, expected, index) in [("chrome.exe", "Quicker", 1), ("code.exe", "EaClip", 0)] {
        let context = TargetContext {
            process: Some(process),
            role: omnitrigger_core::WindowRole::Application,
        };
        let (view, keys) = resolve_for_target(&wheel, &scenes, context.process, context);
        assert_eq!(view.slots.len(), 1);
        assert_eq!(keys[0].source_index, index);
        assert_eq!(label(&view.slots[0].action, false), expected);
    }
}

fn sample() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        slot(ActionSpec::External(launcher())),
        slot(direct(Verb::ClipToggle)),
        WheelSlot {
            label: "文件菜单".into(),
            ..slot(direct(Verb::FileMenu))
        },
        WheelSlot {
            label: "编辑轮盘".into(),
            ..slot(ActionSpec::EditWheel {})
        },
    ];
    wheel
}

#[test]
#[ignore = "独立隐藏轮盘，使用合成场景与请求队列，不运行实际动作"]
fn isolated_hub() {
    use gpui::{AppContext, Application, WindowOptions};
    use omnitrigger_windows::PanelKey;

    let (done, verified) = std::sync::mpsc::channel();
    Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            let (tx, rx) = std::sync::mpsc::sync_channel(8);
            let handle = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |window, cx| cx.new(|cx| RadialWheel::new(tx, UiWake::new(), window, cx)),
                )
                .unwrap();
            handle
                .update(cx, |view, window, cx| {
                    let source = |v: &RadialWheel| {
                        v.selected_entry()
                            .map(|(_, s)| label(&s.action, v.test_data))
                    };
                    view.present(sample(), 1, vec![None; 4], false, window, cx);
                    assert_eq!(source(view), None);
                    view.begin_drag((200, 200), 30, (200, 70), 1., cx);
                    assert_eq!(source(view), Some("Quicker"));
                    drop(view.hub(260.));
                    view.update_drag((330, 200), cx);
                    assert_eq!(source(view), Some("EaClip"));
                    view.update_drag((200, 200), cx);
                    assert_eq!(source(view), None);
                    view.present(
                        sample(),
                        2,
                        vec![Some("已停用".into()), None, None, None],
                        false,
                        window,
                        cx,
                    );
                    view.navigation_key(PanelKey::Digit(1), window, cx);
                    assert_eq!(source(view), Some("Quicker"));
                    assert_eq!(view.error.as_deref(), Some("已停用"));
                    assert!(rx.try_recv().is_err());
                    view.navigation_key(PanelKey::Right, window, cx);
                    assert_eq!(source(view), Some("EaClip"));
                    assert!(view.error.is_none());
                    drop(view.hub(260.));
                    view.navigation_key(PanelKey::Enter, window, cx);
                    assert!(matches!(
                        rx.try_recv(),
                        Ok(WheelRequest::Run {
                            slot: 1,
                            generation: 2,
                            ..
                        })
                    ));
                    assert!(rx.try_recv().is_err());
                    view.present(sample(), 3, vec![None; 4], true, window, cx);
                    view.navigation_key(PanelKey::Right, window, cx);
                    view.navigation_key(PanelKey::Right, window, cx);
                    assert_eq!(source(view), Some("本档历史"));
                })
                .unwrap();
            done.send(()).unwrap();
            cx.quit();
        });
    verified.recv().unwrap();
}
