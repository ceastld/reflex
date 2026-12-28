use crate::{eaclip::Verb, legacy_wheel, wheels::WheelSlot};

/// 仅在原动作已判定不可用时提供提示。浮窗不显示旧程序路径、动作参数或诊断原文。
pub(super) fn unavailable(slot: &WheelSlot, test_data: bool) -> Option<&'static str> {
    match (legacy_wheel::recognize(slot)?, test_data) {
        (Verb::FileMenu, false) => Some("文件菜单 · 旧入口不可用，可在「轨道轮盘」更换为 EaClip。"),
        (Verb::ClipToggle, false) => {
            Some("剪贴板 · 旧动作包不可用，可在「轨道轮盘」更换为 EaClip。")
        }
        (Verb::FileMenu, true) => Some("文件菜单 · 旧入口不可用，请检查测试档设置。"),
        (Verb::ClipToggle, true) => Some("剪贴板 · 旧动作包不可用，请检查测试档设置。"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::CommandAction, external_action::ExternalAction, ActionSpec};

    #[test]
    fn only_recognized_old_slots_get_a_private_profile_specific_hint() {
        let menu = ActionSpec::External(ExternalAction {
            provider: "Quicker".into(),
            command: CommandAction {
                program: r"C:\private\QuickerStarter.exe".into(),
                args: vec!["quicker:runaction:12345678-1234-4abc-8def-0123456789ab".into()],
                working_directory: None,
            },
            disabled_reason: None,
        });
        let clip = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
            package_id: "examples.n10-rust".into(),
            action_id: "toggle".into(),
            action_version: 1,
            input: serde_json::json!({"dataRoot":"private"}),
        });
        for (label, action) in [("文件菜单", menu), ("剪贴板", clip)] {
            let mut slot = WheelSlot {
                label: label.into(),
                action,
                position: None,
                scene: None,
            };
            for test_data in [false, true] {
                let hint = unavailable(&slot, test_data).unwrap();
                assert!(hint.starts_with(label));
                assert_eq!(hint.contains("EaClip"), !test_data);
                assert!(!hint.contains("private") && !hint.contains("12345678"));
            }
            slot.label = "其他".into();
            assert!(unavailable(&slot, false).is_none());
            slot.label = label.into();
            slot.action = ActionSpec::Notification;
            assert!(unavailable(&slot, false).is_none());
        }
    }
}
