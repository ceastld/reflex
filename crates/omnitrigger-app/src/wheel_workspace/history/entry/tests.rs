use super::*;
use crate::{
    execution::CommandAction,
    external_action::ExternalAction,
    settings,
    wheels::{WheelPosition, Wheels},
};

fn fixture() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    let launcher = |id: &str| {
        ActionSpec::External(ExternalAction {
            provider: "Quicker".into(),
            command: CommandAction {
                program: r"C:\Synthetic Old Tools\QuickerStarter.exe".into(),
                args: vec![format!("quicker:runaction:{id}")],
                working_directory: None,
            },
            disabled_reason: None,
        })
    };
    let menu = launcher("12345678-1234-4abc-8def-0123456789ab");
    let clipboard = launcher("12345678-1234-4abc-8def-0123456789ac");
    let clip = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
        package_id: "examples.n10-rust".into(),
        action_id: "toggle".into(),
        action_version: 1,
        input: serde_json::json!({"profile":"product","dataRoot":"synthetic"}),
    });
    let slot = |label: &str, action: ActionSpec, sector| WheelSlot {
        label: label.into(),
        action,
        scene: None,
        position: Some(WheelPosition {
            ring: 1,
            sector,
            sectors: 8,
            half_step: false,
        }),
    };
    wheel.slots = vec![
        slot("文件菜单", menu.clone(), 0),
        slot("剪贴板", clip, 1),
        slot("别名", menu, 2),
        slot("剪贴板", clipboard, 3),
    ];
    wheel
        .copy_layout_to_application(None, "example.exe")
        .unwrap();
    wheel.validate().unwrap();
    wheel
}

#[test]
fn exact_source_and_label_limit_each_offer_even_when_the_other_command_is_valid() {
    let mut source = fixture();
    let slots = &mut source.app_overrides[0].slots;
    for i in [0, 3] {
        let ActionSpec::External(external) = &mut slots[i].action else {
            panic!()
        };
        external.command.args[0] = external.command.args[0].replace("12345678", "87654321");
    }
    let ActionSpec::Invoke(call) = &mut slots[1].action else {
        panic!()
    };
    call.input["dataRoot"] = serde_json::json!("different");
    for (index, verb) in [
        (0, Verb::FileMenu),
        (1, Verb::ClipToggle),
        (3, Verb::ClipToggle),
    ] {
        let mut change = Change::new(&source, None, source.slots[index].clone(), verb, false);
        change.select_all(true);
        assert_eq!(change.count(), 1);
        assert_eq!(recognize(&change.source), Some(verb));
    }
    assert!(recognize(&source.slots[2]).is_none());
}

#[test]
fn showing_history_preserves_the_legacy_label_boundary_and_requires_explicit_picks() {
    let mut wheel = fixture();
    let mut alias = wheel.slots[1].clone();
    alias.label = "另一个入口".into();
    alias.position.as_mut().unwrap().sector = 4;
    wheel.slots.push(alias);
    let mut change = Change::new(&wheel, None, wheel.slots[1].clone(), Verb::ClipShow, false);
    assert_eq!((change.others.len(), change.count()), (1, 1));
    let mut expected = wheel.clone();
    let scenes = CompiledScenes::default();
    assert!(change
        .apply(&mut wheel, None, Some((1, 1)), &scenes, true)
        .is_err());
    assert_eq!(wheel, expected);
    for picked in [false, true] {
        let mut actual = wheel.clone();
        change.select_all(picked);
        change
            .apply(&mut actual, None, Some((1, 1)), &scenes, false)
            .unwrap();
        let show = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipShow));
        expected.slots[1].action = show.clone();
        if picked {
            expected.app_overrides[0].slots[1].action = show;
        }
        assert_eq!(actual, expected);
    }
}

#[test]
fn quicker_clipboard_only_offers_identical_named_calls_including_hidden_scenes() {
    let mut wheel = fixture();
    let source = wheel.slots[3].clone();
    let app = &mut wheel.app_overrides[0].slots;
    app.push(WheelSlot {
        scene: Some("work".into()),
        ..source.clone()
    });
    let mut alias = source.clone();
    alias.label = "其他".into();
    alias.position.as_mut().unwrap().sector = 4;
    app.push(alias);
    let mut other = source.clone();
    other.position.as_mut().unwrap().sector = 5;
    let ActionSpec::External(entry) = &mut other.action else {
        panic!()
    };
    entry.command.program = r"C:\Other\QuickerStarter.exe".into();
    app.push(other);
    let scenes = crate::scenes::compile(
        &serde_json::from_value(
            serde_json::json!({"work":{"process_scope":{"allow":["example"]}}}),
        )
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    crate::wheel_scenes::check_wheel(&wheel, &scenes).unwrap();
    assert!(!legacy_replacement(&source, Verb::FileMenu));
    for verb in [Verb::ClipToggle, Verb::ClipShow] {
        assert!(legacy_replacement(&source, verb));
        let mut change = Change::new(&wheel, None, source.clone(), verb, false);
        assert_eq!((change.others.len(), change.count()), (2, 1));
        let mut expected = wheel.clone();
        expected.slots[3].action = change.action();
        for pick in [false, true] {
            let mut actual = wheel.clone();
            change.select_all(pick);
            if pick {
                for i in [3, 4] {
                    expected.app_overrides[0].slots[i].action = change.action();
                }
            }
            change
                .apply(&mut actual, None, Some((1, 3)), &scenes, false)
                .unwrap();
            assert_eq!(actual, expected);
        }
    }
}

impl Workspace {
    /// 临时窗口、空动作库、模拟日常 EaClip，不启动外部程序。
    pub(crate) fn check_legacy_entries(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let bindings = settings::load_from(&path).unwrap();
        let mut expected = self.wheels.clone();
        expected.wheels[0] = fixture();
        expected
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(expected.clone(), cx);
        self.select_wheel(expected.wheels[0].id.clone(), cx);
        for (sector, verb) in [
            (0u8, Verb::FileMenu),
            (1, Verb::ClipToggle),
            (3, Verb::ClipToggle),
        ] {
            let i = usize::from(sector);
            let slot = &expected.wheels[0].slots[i];
            assert!(self.action_unavailable_reason(&slot.action).is_some());
            self.select_wheel_cell((1, sector), cx);
            self.test_data = true;
            assert!(self.legacy_slot_entry(slot, true, cx).is_none());
            self.test_data = false;
            assert!(self.legacy_slot_entry(slot, true, cx).is_some());
            let entry = self.legacy_entry(slot).unwrap();
            self.select_wheel_cell((1, 2), cx);
            self.open_legacy_entry(&entry, cx);
            assert!(self.wheel_history_change.is_none());
            self.select_wheel_cell((1, sector), cx);
            self.open_legacy_entry(&entry, cx);
            let old = self.wheel_history_change.clone().unwrap();
            assert_eq!(old.verb, verb);
            assert_eq!((old.others.len(), old.count()), (1, 1));
            self.set_wheel_replacing(false, cx);
            self.confirm_history_change(&old, cx);
            assert_eq!(Wheels::load(&path).unwrap(), expected);
            self.open_legacy_entry(&entry, cx);
            let current = self.wheel_history_change.clone().unwrap();
            self.confirm_history_change(&old, cx);
            assert_eq!(Wheels::load(&path).unwrap(), expected);
            self.confirm_history_change(&current, cx);
            let replacement = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            expected.wheels[0].slots[i].action = replacement.clone();
            assert_eq!(self.wheels, expected, "{:?}", self.error);
            assert_eq!(Wheels::load(&path).unwrap(), expected);
            assert!(self.action_available(&replacement));
            assert!(self.legacy_entry(&expected.wheels[0].slots[i]).is_none());
            assert!(self.wheel_history_change.is_none());
        }
        // 主布局仍是切换。应用内旧动作包和 Quicker 调用各自改为只打开。
        self.set_wheel_scope(Some(WheelScope::App("example.exe".into())), cx);
        for sector in [1, 3] {
            self.select_wheel_cell((1, sector), cx);
            for save in [false, true] {
                self.set_wheel_replacing(true, cx);
                self.put_wheel_eaclip(Verb::ClipShow, cx);
                let change = self.wheel_history_change.clone().unwrap();
                assert_eq!(change.verb, Verb::ClipShow);
                assert!(change.others.is_empty());
                assert_eq!(Wheels::load(&path).unwrap(), expected);
                if save {
                    expected.wheels[0].app_overrides[0].slots[usize::from(sector)].action =
                        change.action();
                } else {
                    self.set_wheel_replacing(false, cx);
                }
                self.confirm_history_change(&change, cx);
                assert_eq!(Wheels::load(&path).unwrap(), expected);
                assert!(self.wheel_history_change.is_none());
            }
        }
        self.set_wheel_scope(None, cx);
        assert_eq!(settings::load_from(&path).unwrap(), bindings);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
    }
}
