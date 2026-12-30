use super::*;
use serde_json::{json, Value};
#[test]
#[ignore = "本机只读核对已运行的 EaClip 版本，不启动宿主、不执行动作"]
fn running_host_supports_copy() -> Result<(), String> {
    let dir = root()?;
    let peer = crate::eaclip::listener(&dir, true)?.ok_or("未发现正在运行的 EaClip。")?;
    let host = Host::new(&dir, peer);
    if !host.ready()? {
        return Err(HOST_VERSION.into());
    }
    check_running_host(&host)
}

#[test]
fn requires_standalone_running_host_with_matching_build_identity() {
    fn info(version: &str, debug: bool) -> Value {
        json!({
            "clipHost": {
                "fileVersion":version,"assemblyVersion":version,
                "isDebugConfiguration":debug,
            },
            "quicker":{"connected":false},
        })
    }
    for (version, debug) in [("0.34.9", false), ("0.34.10", true), ("0.35.0", false)] {
        let data = info(version, debug);
        assert_eq!(check_host(&data, debug), Ok(()));
        assert_eq!(check_host(&data, !debug), Err(HOST_VERSION));
        for field in ["fileVersion", "assemblyVersion", "isDebugConfiguration"] {
            let mut bad = data.clone();
            bad["clipHost"][field] = Value::Null;
            assert_eq!(check_host(&bad, debug), Err(HOST_VERSION));
        }
        for connected in [json!(true), Value::Null, json!("false")] {
            let mut bad = data.clone();
            bad["quicker"]["connected"] = connected;
            assert_eq!(check_host(&bad, debug), Err(HOST_VERSION));
        }
    }
    for version in [
        "",
        "0.3.99",
        "0.34.9-alpha",
        "0.34.8",
        "0.34",
        "not-a-version",
    ] {
        assert_eq!(check_host(&info(version, false), false), Err(HOST_VERSION));
    }
}

#[test]
fn only_allowed_sources_get_as_far_as_focus_checks() {
    use WindowRole::{Application, Desktop, Taskbar, Unknown};
    for name in [
        "cmd.exe",
        "pwsh.exe",
        "PowerShell.EXE",
        "WindowsTerminal.exe",
        "ConHost",
        "putty.exe",
        "mstsc.exe",
        "cliphost-app.exe",
        "omnitrigger.exe",
        "",
    ] {
        assert_eq!(source(name, Application), Err(UNSAFE), "{name}");
        assert!(!supports_application(name));
    }
    for name in ["devenv.exe", "Code.exe", "rider64.exe"] {
        assert_eq!(source(name, Application), Ok(Source::Editor));
        assert!(supports_application(name));
    }
    for role in [Application, Desktop] {
        assert_eq!(source("Explorer.EXE", role), Ok(Source::Shell));
    }
    assert_eq!(source("chrome.exe", Application), Ok(Source::Application));
    assert_eq!(source("POWERPNT.EXE", Application), Ok(Source::Application));
    assert!(source("third-party.exe", Desktop).is_err());
    for role in [Unknown, Taskbar] {
        assert!(source("explorer.exe", role).is_err());
    }
}

#[test]
fn connection_wait_keeps_the_copy_deadline_and_allows_only_unreleased_keys() {
    use CopyFocusError::{Busy, Changed, Protected};
    for state in [Ok(()), Err(Busy)] {
        assert_eq!(waiting_focus(Duration::ZERO, state), Ok(()));
        assert_eq!(waiting_focus(COPY_WINDOW, state).unwrap_err(), FOCUS);
    }
    assert_eq!(
        waiting_focus(Duration::ZERO, Err(Changed)).unwrap_err(),
        FOCUS
    );
    assert_eq!(
        waiting_focus(Duration::ZERO, Err(Protected)).unwrap_err(),
        UNSAFE
    );
}

#[test]
fn waits_only_for_release_and_never_retargets() {
    use CopyFocusError::{Busy, Changed, Protected};
    let mut steps = [Err(Busy), Err(Busy), Ok(())].into_iter();
    let mut waits = 0;
    assert!(wait_release(|| steps.next().unwrap(), || waits += 1).is_ok());
    assert_eq!(waits, 2);
    for (failure, message) in [(Changed, FOCUS), (Protected, UNSAFE)] {
        let mut check = [Err(Busy), Err(failure), Ok(())].into_iter();
        assert_eq!(wait_release(|| check.next().unwrap(), || {}), Err(message));
        assert_eq!(check.next(), Some(Ok(())));
    }
    let mut waits = 0;
    assert_eq!(wait_release(|| Err(Busy), || waits += 1), Err(BUSY));
    assert_eq!(waits, 20);
}

#[test]
fn explicit_copy_and_text_draft_cannot_substitute_for_one_another() {
    let copy = Verb::CollectCopy;
    assert!(copy.needs_target() && copy.opens_draft());
    assert!(copy.request(0, None).is_err());
    assert!(copy.request(10, Some("untrusted")).is_err());
    assert_eq!(
        copy.request(10, None).unwrap(),
        json!({
            "line":"collect clip",
            "context":{"targetWindowHandle":10,"isAutomaticRun":false,"triggerType":0}
        })
    );
    assert!(Verb::CollectSelection.request(10, None).is_err());
    assert_eq!(
        Verb::CollectSelection.request(10, Some("a")).unwrap()["line"],
        "collect text --data \"a\""
    );
}
