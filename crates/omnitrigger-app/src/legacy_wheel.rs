//! 首页、轮盘编辑器与运行提示共用旧入口识别。轮盘停用偏好使用独立判定。
use crate::{eaclip::Verb, external_action::ExternalAction, wheels::WheelSlot, ActionSpec};

/// 只识别配置中声明的启动器。显示来源和统计依赖时，带参数和已停用的入口也算。
pub(crate) fn quicker_launcher(entry: &ExternalAction) -> bool {
    entry.provider.trim().eq_ignore_ascii_case("Quicker") && starter_path(&entry.command.program)
}

fn starter_path(program: &str) -> bool {
    let path = std::path::Path::new(program);
    path.is_absolute()
        && path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case(std::ffi::OsStr::new("QuickerStarter.exe"))
        })
}

/// 面板和历史只标记已确认的调用。查询参数只用于识别来源，不能用于替换动作。
pub(crate) fn calls_quicker(action: &ActionSpec) -> bool {
    match action {
        ActionSpec::External(entry) => quicker_launcher(entry),
        ActionSpec::Command(command) => {
            let [arg] = command.args.as_slice() else {
                return false;
            };
            let uri = arg.split_once('?').map_or(arg.as_str(), |(uri, _)| uri);
            starter_path(&command.program) && action_uri(uri).is_some()
        }
        _ => false,
    }
}

/// 仅供轮盘显式停用时使用。按程序名或声明的来源拦截，不推断动作身份和参数。
pub(crate) fn direct_quicker_call(action: &ActionSpec) -> bool {
    opens_quicker(action)
        || matches!(action, ActionSpec::External(entry)
            if entry.provider.trim().eq_ignore_ascii_case("Quicker"))
}

/// 监听和面板根据直接启动的程序阻止自动回退，不从参数或显示名称推断用途。
pub(crate) fn opens_quicker(action: &ActionSpec) -> bool {
    use crate::local_action::LocalStep;

    match action {
        ActionSpec::Command(command) => quicker_program(&command.program, true),
        ActionSpec::External(entry) => quicker_program(&entry.command.program, true),
        ActionSpec::Local(local) => local.steps.iter().any(|step| {
            matches!(step, LocalStep::Open { target }
                if drive_path(target) && !target.contains("${") && quicker_program(target, false))
        }),
        _ => false,
    }
}

fn drive_path(value: &str) -> bool {
    matches!(value.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

fn quicker_program(program: &str, implicit_exe: bool) -> bool {
    // 程序可写裸文件名或相对路径。网址末尾的文件名不是本机程序。
    let program = match program.as_bytes() {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => &program[2..],
        _ => program,
    };
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    (name.eq_ignore_ascii_case("QuickerStarter.exe")
        || name.eq_ignore_ascii_case("Quicker.exe")
        || (implicit_exe
            && (name.eq_ignore_ascii_case("QuickerStarter")
                || name.eq_ignore_ascii_case("Quicker"))))
        && (!program.contains(':') || std::path::Path::new(program).is_absolute())
}

/// 轮盘和面板只展示已知类别，不拼接自由填写的来源、可执行文件路径或参数。
pub(crate) fn source_label(action: &ActionSpec) -> Option<&'static str> {
    if calls_quicker(action) {
        return Some("Quicker");
    }
    match action {
        ActionSpec::External(_) => Some("外部动作"),
        ActionSpec::Invoke(_) if product_clip(action) => Some("旧动作包"),
        ActionSpec::Invoke(_) => Some("动作包"),
        _ => None,
    }
}

pub(crate) fn legacy_id(action: &ActionSpec) -> Option<uuid::Uuid> {
    let ActionSpec::External(entry) = action else {
        return None;
    };
    if entry.disabled_reason.is_some()
        || entry.command.working_directory.is_some()
        || entry.provider != entry.provider.trim()
        || !quicker_launcher(entry)
    {
        return None;
    }
    let [arg] = entry.command.args.as_slice() else {
        return None;
    };
    action_uri(arg)
}

fn action_uri(arg: &str) -> Option<uuid::Uuid> {
    let id = arg.strip_prefix("quicker:runaction:")?;
    if id.len() != 36 {
        return None;
    }
    uuid::Uuid::parse_str(id).ok().filter(|v| !v.is_nil())
}

pub(crate) fn product_clip(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Invoke(call)
            if call.package_id == "examples.n10-rust" && call.action_id == "toggle"
                && call.action_version == 1 && call.input.is_object()
                && call.input.get("profile").is_none_or(|p| p == "product"))
}

/// 来源展示可以识别带参数的启动器，建议更换则只接受名称和调用格式都匹配的旧格。
pub(crate) fn quicker_history(slot: &WheelSlot) -> Option<Verb> {
    let verb = match slot.label.as_str() {
        "文件菜单" => Verb::FileMenu,
        "剪贴板" => Verb::ClipToggle,
        _ => return None,
    };
    legacy_id(&slot.action).map(|_| verb)
}

pub(crate) fn recognize(slot: &WheelSlot) -> Option<Verb> {
    if slot.label == "剪贴板" && product_clip(&slot.action) {
        Some(Verb::ClipToggle)
    } else {
        quicker_history(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        execution::CommandAction,
        local_action::{LocalAction, LocalStep},
        plugins::PluginActionRef,
    };

    fn command(program: &str) -> CommandAction {
        CommandAction {
            program: program.into(),
            args: vec![],
            working_directory: None,
        }
    }

    #[test]
    fn wheel_guard_recognizes_direct_programs_without_widening_legacy_identity() {
        for program in [
            "Quicker.exe",
            "QuickerStarter",
            "C:/Tools/Quicker",
            "D:Quicker.exe",
            r"D:tools\QuickerStarter",
            r"C:\Tools\QUICKERSTARTER.EXE",
            "./Quicker.exe",
        ] {
            let action = ActionSpec::Command(command(program));
            assert!(direct_quicker_call(&action));
            assert!(opens_quicker(&action));
            assert!(!calls_quicker(&action));
        }
        for (provider, program) in [
            ("其他工具", "C:/Quicker.exe"),
            (" quicker ", "C:/custom.exe"),
        ] {
            let action = ActionSpec::External(ExternalAction {
                provider: provider.into(),
                command: command(program),
                disabled_reason: Some("已停用".into()),
            });
            assert!(direct_quicker_call(&action));
            assert_eq!(opens_quicker(&action), provider == "其他工具");
            assert!(!calls_quicker(&action));
            assert_eq!(legacy_id(&action), None);
        }
        let mut other = command("C:/Quicker/EaClip/cliphost-gpui.exe");
        other.args.push("QuickerStarter.exe".into());
        assert!(!direct_quicker_call(&ActionSpec::Command(other)));
        assert!(!direct_quicker_call(&ActionSpec::Plugin(
            PluginActionRef::eaclip(Verb::ClipToggle)
        )));
    }

    #[test]
    fn parameterized_action_uri_never_authorizes_replacement() {
        let mut starter = command(if cfg!(windows) {
            r"C:\Synthetic\QuickerStarter.exe"
        } else {
            "/synthetic/QuickerStarter.exe"
        });
        starter
            .args
            .push("quicker:runaction:00000000-0000-0000-0000-000000000001?value".into());
        let program = ActionSpec::Command(starter.clone());
        assert!(calls_quicker(&program));
        let declared = ActionSpec::External(ExternalAction {
            provider: "Quicker".into(),
            command: starter,
            disabled_reason: None,
        });
        for action in [program, declared] {
            assert!(opens_quicker(&action));
            assert_eq!(legacy_id(&action), None);
        }
    }

    #[test]
    fn wheel_guard_checks_only_literal_local_open_steps() {
        let local = |target: &str| {
            ActionSpec::Local(LocalAction {
                version: 1,
                steps: vec![
                    LocalStep::SetClipboard {
                        text: "C:/Quicker.exe".into(),
                    },
                    LocalStep::ReadClipboard {
                        variable: "clip".into(),
                    },
                    LocalStep::Open {
                        target: target.into(),
                    },
                ],
            })
        };
        assert!(direct_quicker_call(&local("C:/Tools/QuickerStarter.exe")));
        for target in [
            "https://example.test/Quicker.exe",
            "C:/Quicker.exe.txt",
            "C:/Quicker",
            "C:/Quicker/EaClip.exe",
            "C:/${clip}/Quicker.exe",
            "${clip}",
        ] {
            assert!(!direct_quicker_call(&local(target)));
        }
    }
}
