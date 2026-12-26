use crate::settings::{ActionSpec, Binding};
use omnitrigger_core::{ProcessIdentity, ProcessScope, WindowRole};
use std::cmp::Reverse;

/// 轮盘布局用 @desktop 表示桌面，触发器名单中的 @ 则表示应用集合。
pub(crate) fn application_scope(process: &str) -> Result<ProcessScope, String> {
    let (identity, name) = if process.eq_ignore_ascii_case("@desktop") {
        (ProcessIdentity::ShellContext, WindowRole::Desktop.as_str())
    } else if process.starts_with('@') {
        return Err("请指定单个进程文件名，桌面请使用 @desktop。".into());
    } else {
        (ProcessIdentity::Executable, process)
    };
    let scope = ProcessScope {
        identity,
        allow: vec![name.to_owned()],
        deny: Vec::new(),
    };
    scope.validate().map_err(|error| error.to_string())?;
    Ok(scope)
}

/// 仅按前台范围选择呼出方式。编辑时没有指针上下文，其他条件由界面随绑定展示。
pub(crate) fn application_binding<'a>(
    bindings: &'a [Binding],
    wheel_id: &str,
    process: &str,
) -> Option<&'a Binding> {
    let (image, role) = match application_scope(process).ok()?.identity {
        ProcessIdentity::Executable => (process, WindowRole::Application),
        ProcessIdentity::ShellContext => ("explorer.exe", WindowRole::Desktop),
    };
    bindings
        .iter()
        .filter(|binding| {
            matches!(&binding.action, ActionSpec::ShowWheel(reference) if reference.wheel_id == wheel_id)
                && binding.spec.process_scope.normalized().is_ok_and(|scope| {
                    scope.matches(Some(image), role)
                })
        })
        .min_by_key(|binding| (!binding.enabled, Reverse(binding.spec.process_scope.specificity())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::WheelActionRef;
    use omnitrigger_core::{PointerRegion, ScreenEdge, TriggerCondition};

    fn binding(id: u64, scope: ProcessScope) -> Binding {
        let mut binding = crate::settings::defaults().remove(0);
        binding.spec.id = id;
        binding.spec.process_scope = scope;
        binding.action = ActionSpec::ShowWheel(WheelActionRef {
            wheel_id: "edit".into(),
        });
        binding
    }

    #[test]
    fn enabled_then_specific_then_first_matching_binding_wins() {
        let chrome = application_scope("Chrome.EXE").unwrap();
        let mut bindings = [
            binding(1, ProcessScope::default()),
            binding(2, chrome.clone()),
            binding(3, chrome),
        ];
        bindings[1].spec.pointer_scope = application_scope("editor").unwrap();
        bindings[1]
            .spec
            .conditions
            .push(TriggerCondition::PointerRegion(
                PointerRegion::ScreenBoundary {
                    edge: ScreenEdge::Top,
                },
            ));
        let selected = |rows: &[Binding]| {
            application_binding(rows, "edit", "CHROME").map(|binding| binding.spec.id)
        };
        assert_eq!(selected(&bindings), Some(2));
        bindings[1].enabled = false;
        assert_eq!(selected(&bindings), Some(3));
        bindings[2].enabled = false;
        assert_eq!(selected(&bindings), Some(1));
        bindings[0].enabled = false;
        assert_eq!(selected(&bindings), Some(2));
    }

    #[test]
    fn another_wheel_or_an_excluded_application_is_never_offered() {
        let mut excluded = application_scope("chrome").unwrap();
        excluded.allow.push("msedge".into());
        excluded.deny.push("CHROME.EXE".into());
        let bindings = [
            binding(1, application_scope("firefox").unwrap()),
            binding(2, excluded),
        ];
        assert!(application_binding(&bindings, "edit", "chrome.exe").is_none());
        assert!(application_binding(&bindings, "other", "firefox.exe").is_none());
        assert_eq!(
            application_binding(&bindings, "edit", "MSEDGE.EXE"),
            Some(&bindings[1])
        );
    }

    #[test]
    fn desktop_binding_does_not_target_explorer_or_taskbar_windows() {
        let desktop = application_scope("@Desktop").unwrap();
        assert_eq!(desktop.identity, ProcessIdentity::ShellContext);
        assert!(!desktop.matches(Some("explorer.exe"), WindowRole::Taskbar));
        let bindings = [binding(1, desktop)];
        assert_eq!(
            application_binding(&bindings, "edit", "@desktop"),
            Some(&bindings[0])
        );
        assert!(application_binding(&bindings, "edit", "Explorer.EXE").is_none());
    }

    #[test]
    fn invalid_process_or_set_reference_cannot_fall_back_to_global() {
        let bindings = [binding(1, ProcessScope::default())];
        for process in [
            "",
            ".exe",
            "@browsers",
            "@desktop.exe",
            "chrome;edge",
            " *.exe",
            r"C:\chrome.exe",
        ] {
            assert!(application_scope(process).is_err(), "{process}");
            assert!(application_binding(&bindings, "edit", process).is_none());
        }
    }
}
