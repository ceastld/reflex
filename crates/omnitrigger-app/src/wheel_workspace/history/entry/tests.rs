use super::*;
use crate::{
    execution::CommandAction,
    external_action::ExternalAction,
    settings,
    wheels::{WheelPosition, Wheels},
};

fn fixture() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    let menu = ActionSpec::External(ExternalAction {
        provider: "Quicker".into(),
        command: CommandAction {
            program: r"C:\Synthetic Old Tools\QuickerStarter.exe".into(),
            args: vec!["quicker:runaction:12345678-1234-4abc-8def-0123456789ab".into()],
            working_directory: None,
        },
        disabled_reason: None,
    });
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
    let ActionSpec::External(external) = &mut slots[0].action else {
        panic!()
    };
    external.command.args[0] = external.command.args[0].replace("12345678", "87654321");
    let ActionSpec::Invoke(call) = &mut slots[1].action else {
        panic!()
    };
    call.input["dataRoot"] = serde_json::json!("different");
    for (index, verb) in [(0, Verb::FileMenu), (1, Verb::ClipToggle)] {
        let mut change = Change::new(&source, None, source.slots[index].clone(), verb, false);
        change.select_all(true);
        assert_eq!(change.count(), 1);
        assert_eq!(recognize(&change.source), Some(verb));
    }
    assert!(recognize(&source.slots[2]).is_none());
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
        for (sector, verb) in [(0u8, Verb::FileMenu), (1u8, Verb::ClipToggle)] {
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
        assert_eq!(settings::load_from(&path).unwrap(), bindings);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
    }
}
