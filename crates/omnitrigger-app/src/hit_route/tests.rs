use super::*;
use crate::{
    eaclip, execution::CommandAction, external_action::ExternalAction, plugins::PluginActionRef,
};
use serde_json::json;
use ExecutionOutcome::*;

const PRIVATE: &str = "PRIVATE 路径、凭据或回执";

fn event(id: u64, invocation_id: u64, outcome: ExecutionOutcome) -> ExecutionEvent {
    ExecutionEvent {
        id,
        invocation_id,
        outcome,
    }
}

fn launcher() -> ActionSpec {
    ActionSpec::External(ExternalAction {
        provider: "Quicker".into(),
        command: CommandAction {
            program: r"C:\PRIVATE\QuickerStarter.exe".into(),
            args: vec![PRIVATE.into()],
            working_directory: None,
        },
        disabled_reason: None,
    })
}

fn plugin(verb: Verb) -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
}

#[test]
fn same_action_accepts_only_its_own_host_receipt_once() {
    let mut first = Route::for_action(&plugin(Verb::FileMenu), false);
    assert_eq!(first, Route::panel(Verb::FileMenu));
    assert_eq!(first.label(), Some("EaClip"));
    assert_eq!(first.action_label(), Some("文件菜单"));
    assert_eq!(first.status(), Some("未提交"));
    let mut next = first.clone();
    first.submitted(7, 31);
    next.submitted(7, 32);
    let done = event(7, 31, HostReply(Ok(PRIVATE)));
    assert!(!next.finish(&done));
    assert!(!first.finish(&event(9, 31, HostReply(Ok(PRIVATE)))));
    assert!(!first.finish(&event(7, 31, Started { pid: 10 })));
    assert_eq!(first.status(), Some("等待回执"));
    first.submitted(7, 32);
    assert!(first.finish(&done));
    first.submitted(7, 32);
    let failed = event(7, 32, HostReply(Err(PRIVATE.into())));
    assert!(!first.finish(&failed));
    assert!(!first.finish(&done));
    assert!(next.finish(&failed));
    assert_eq!(first.status(), Some("已接收"));
    assert_eq!(next.status(), Some("未确认"));
    assert!(!format!("{first:?} {next:?}").contains("PRIVATE"));
}

#[test]
fn local_rejections_are_distinct_from_missing_or_ambiguous_receipts() {
    for (outcome, expected) in [
        (HostReply(Err(eaclip::MENU_WRONG_WINDOW.into())), "未提交"),
        (
            HostReply(Err(eaclip::collect_copy::HOST_VERSION.into())),
            "未提交",
        ),
        (
            HostReply(Err(format!(
                "{}{PRIVATE}",
                eaclip::collect_copy::HOST_VERSION
            ))),
            "未确认",
        ),
        (HostReply(Err(eaclip::UNCONFIRMED.into())), "未确认"),
        (
            HostReply(Err(format!("{}{PRIVATE}", eaclip::HOST_BUSY))),
            "未确认",
        ),
        (
            Failed {
                message: PRIVATE.into(),
            },
            "未提交",
        ),
        (
            Unknown {
                message: PRIVATE.into(),
            },
            "未确认",
        ),
    ] {
        let mut route = Route::panel(Verb::FileMenu);
        route.submitted(3, 6);
        assert!(route.finish(&event(3, 6, outcome)));
        assert_eq!(route.status(), Some(expected));
        assert!(!format!("{route:?}").contains("PRIVATE"));
    }
}

#[test]
fn external_receipts_describe_only_the_launcher() {
    let mut action = launcher();
    let mut route = Route::for_action(&action, false);
    assert_eq!(route.label(), Some("Quicker"));
    assert_eq!(route.action_label(), None);
    route.submitted(1, 2);
    assert!(!route.finish(&event(1, 2, HostReply(Ok(PRIVATE)))));
    assert!(route.finish(&event(1, 2, Started { pid: 33 })));
    for success in [true, false] {
        let exit = event(
            1,
            2,
            Finished {
                code: Some(0),
                success,
            },
        );
        assert!(!route.finish(&exit));
        assert_eq!(route.status(), Some("启动器已启动"));
    }
    assert!(!format!("{route:?}").contains("PRIVATE"));
    let ActionSpec::External(entry) = &mut action else {
        panic!()
    };
    entry.provider = PRIVATE.into();
    let other = Route::for_action(&action, false);
    assert_eq!(other.label(), Some("外部动作"));
    assert_eq!(other.status(), None);
    assert!(!format!("{other:?}").contains("PRIVATE"));
}

#[test]
fn only_exact_daily_actions_track_host_receipts() {
    for verb in eaclip::HISTORY_VERBS.into_iter().chain(eaclip::WHEEL_VERBS) {
        let mut action = plugin(verb);
        let mut route = Route::for_action(&action, false);
        assert_eq!(route.label(), Some("EaClip"));
        assert_eq!(route.action_label(), Some(verb.wheel_label()));
        route.submitted(8, 9);
        assert_eq!(
            route.finish(&event(8, 9, HostReply(Ok(PRIVATE)))),
            !verb.reviews_favorite()
        );
        assert_eq!(route.status().is_none(), verb.reviews_favorite());
        let mut test = Route::for_action(&action, true);
        assert_eq!(
            test.label(),
            eaclip::HISTORY_VERBS.contains(&verb).then_some("本档历史")
        );
        test.submitted(8, 9);
        assert_eq!(test.status(), None);
        let ActionSpec::Plugin(reference) = &mut action else {
            panic!()
        };
        reference.parameters.insert("data".into(), json!(PRIVATE));
        assert_eq!(Route::for_action(&action, false), Route::default());
    }
    assert_eq!(
        Route::for_action(&ActionSpec::Notification, false),
        Route::default()
    );
}

#[test]
fn copied_clipboard_and_search_entries_show_the_effective_profile() {
    let mut call = omnitrigger_actions::ActionCall {
        package_id: "examples.n10-rust".into(),
        action_id: "toggle".into(),
        action_version: 1,
        input: json!({"profile":"product", "dataRoot":PRIVATE}),
    };
    let action = ActionSpec::Invoke(call.clone());
    let old = Route::for_action(&action, false);
    assert_eq!(old.label(), Some("旧动作包"));
    assert_eq!(old.action_label(), Some("剪贴板历史"));
    assert_eq!(old.status(), None);
    assert!(!format!("{old:?}").contains("PRIVATE"));
    assert_eq!(Route::for_action(&action, true).label(), Some("本档历史"));
    call.input["profile"] = json!("script-test");
    assert_eq!(
        Route::for_action(&ActionSpec::Invoke(call), true).label(),
        Some("动作包")
    );
    let command = ActionSpec::Command(CommandAction {
        program: r"C:\PRIVATE\eaclip-cli.exe".into(),
        args: vec![
            "--host".into(),
            r"C:\PRIVATE\cliphost-gpui.exe".into(),
            "search-toggle".into(),
        ],
        working_directory: None,
    });
    assert_eq!(Route::for_action(&command, true).label(), Some("本档历史"));
    assert_eq!(Route::for_action(&command, false).label(), Some("旧命令"));
}
