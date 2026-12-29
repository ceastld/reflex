use crate::{eaclip::Verb, legacy_wheel, wheels::WheelSlot, ActionSpec};

/// 仅在原动作已判定不可用时提供提示。浮窗不显示旧程序路径、动作参数或诊断原文。
pub(super) fn unavailable(slot: &WheelSlot, test_data: bool) -> Option<&'static str> {
    let hint = match (legacy_wheel::recognize(slot), &slot.action, test_data) {
        (Some(Verb::FileMenu), _, false) => {
            "文件菜单 · 旧入口不可用，可在「轨道轮盘」更换为 EaClip。"
        }
        (Some(Verb::FileMenu), _, true) => "文件菜单 · 旧入口不可用，请检查测试档设置。",
        (Some(Verb::ClipToggle), ActionSpec::Invoke(_), false) => {
            "剪贴板 · 旧动作包不可用，可在「轨道轮盘」更换为 EaClip。"
        }
        (Some(Verb::ClipToggle), ActionSpec::Invoke(_), true) => {
            "剪贴板 · 旧动作包不可用，请检查测试档设置。"
        }
        (Some(Verb::ClipToggle), ActionSpec::External(_), false) => {
            "剪贴板 · Quicker 入口不可用，可在「轨道轮盘」更换为 EaClip。"
        }
        (Some(Verb::ClipToggle), ActionSpec::External(_), true) => {
            "剪贴板 · Quicker 入口不可用，请检查测试档设置。"
        }
        (None, ActionSpec::External(entry), _) if legacy_wheel::quicker_launcher(entry) => {
            if entry.disabled_reason.is_some() {
                "此 Quicker 入口已停用，请检查轮盘格设置。"
            } else {
                "此 Quicker 入口不可用，请检查轮盘格设置。"
            }
        }
        _ => return None,
    };
    Some(hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::CommandAction, external_action::ExternalAction};

    fn launcher() -> ExternalAction {
        ExternalAction {
            provider: "Quicker".into(),
            command: CommandAction {
                program: r"C:\private\QuickerStarter.exe".into(),
                args: vec!["quicker:runaction:12345678-1234-4abc-8def-0123456789ab".into()],
                working_directory: None,
            },
            disabled_reason: None,
        }
    }

    #[test]
    fn only_recognized_old_slots_get_a_private_profile_specific_hint() {
        let menu = ActionSpec::External(launcher());
        let clip = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
            package_id: "examples.n10-rust".into(),
            action_id: "toggle".into(),
            action_version: 1,
            input: serde_json::json!({"dataRoot":"private"}),
        });
        for (label, action) in [
            ("文件菜单", menu.clone()),
            ("剪贴板", menu),
            ("剪贴板", clip),
        ] {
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
                assert_eq!(
                    hint.contains("动作包"),
                    matches!(slot.action, ActionSpec::Invoke(_))
                );
                assert!(!hint.contains("private") && !hint.contains("12345678"));
            }
            slot.label = "其他".into();
            if matches!(slot.action, ActionSpec::External(_)) {
                assert_eq!(
                    unavailable(&slot, false),
                    Some("此 Quicker 入口不可用，请检查轮盘格设置。")
                );
            } else {
                assert!(unavailable(&slot, false).is_none());
            }
            slot.label = label.into();
            slot.action = ActionSpec::Notification;
            assert!(unavailable(&slot, false).is_none());
        }
    }

    #[test]
    fn unsupported_launchers_never_offer_migration_or_reveal_parameters_or_reasons() {
        let mut entry = launcher();
        let hint = |entry: &ExternalAction, test_data| {
            unavailable(
                &WheelSlot {
                    label: "剪贴板".into(),
                    action: ActionSpec::External(entry.clone()),
                    position: None,
                    scene: None,
                },
                test_data,
            )
        };
        for disabled in [false, true] {
            entry.command.args.truncate(1);
            entry.disabled_reason = disabled.then(|| r"C:\private\old.txt".into());
            if !disabled {
                entry.command.args.push("private".into());
            }
            for test_data in [false, true] {
                let message = hint(&entry, test_data).unwrap();
                assert_eq!(message.contains("已停用"), disabled);
                assert!(!message.contains("EaClip") && !message.contains("更换"));
                assert!(!message.contains("private") && !message.contains("12345678"));
            }
        }
        entry.provider = "Other".into();
        assert_eq!(hint(&entry, false), None);
        entry.provider = "Quicker".into();
        entry.command.program = r"C:\private\Other.exe".into();
        assert_eq!(hint(&entry, false), None);
    }
}
