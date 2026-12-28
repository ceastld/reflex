use super::*;
use crate::{
    browser_actions::BrowserAction, selection_actions::SelectionAction, trigger_panel::PanelDirect,
};
use BrowserCommand::{CopyMarkdown, CopyTitleUrl, CopyUrl};
use ExecutionOutcome::HostReply;
use HitSource::{Input, Wheel};

const PRIVATE: &str = r"标题 SECRET https://example.test/?q=SECRET C:\SECRET\text.txt";

fn check(notice: Notice, source: HitSource, label: &str, hint: &str) {
    assert!(notice.source == source);
    assert_eq!(notice.label, label);
    assert!(notice.hint.contains(hint), "{}", notice.hint);
    assert!(!notice.hint.contains("SECRET"));
}

fn failure(id: u64, code: &str, effect: &str) -> BrowserEvent {
    BrowserEvent {
        id,
        outcome: BrowserOutcome::Failed {
            code: code.into(),
            message: PRIVATE.into(),
            effect_state: Some(effect.into()),
        },
    }
}

fn host(id: u64, invocation_id: u64, outcome: ExecutionOutcome) -> ExecutionEvent {
    ExecutionEvent {
        id,
        invocation_id,
        outcome,
    }
}

#[test]
fn panel_buttons_consume_only_their_own_terminal_receipt_once() {
    let mut pending = Pending::default();
    let fail = |id, n| host(id, n, HostReply(Err(PRIVATE.into())));
    pending.panel_accepted(7, 31, PanelDirect::Clipboard);
    assert!(pending.panel_reply(&fail(8, 31)).is_none());
    assert!(pending.panel_reply(&fail(7, 30)).is_none());
    assert!(pending
        .panel_reply(&host(7, 31, ExecutionOutcome::Started { pid: 42 }))
        .is_none());
    let done = host(7, 31, HostReply(Ok(PRIVATE)));
    assert!(pending.host_reply(&done).is_none());
    assert!(matches!(pending.panel_reply(&done), Some(Ok("剪贴板历史"))));
    assert!(pending.panel_reply(&fail(7, 31)).is_none());

    pending.host_accepted(7, 32, Verb::FileMenu, Wheel);
    let event = fail(7, 32);
    assert!(pending.panel_reply(&event).is_none());
    check(
        pending.host_reply(&event).unwrap(),
        Wheel,
        "文件菜单",
        "原窗口",
    );
    pending.host_accepted(7, 33, Verb::FileMenu, HitSource::Panel);
    assert!(pending.panel_reply(&fail(7, 33)).is_none());
}

#[test]
fn panel_failures_use_fixed_hints_and_require_an_exact_target_change_code() {
    let mut pending = Pending::default();
    let changed = crate::panel_direct::TARGET_CHANGED;
    for (index, (outcome, hint)) in [
        (
            HostReply(Err(changed.into())),
            "前台已变化，未提交。请回到原窗口重新呼出。",
        ),
        (
            HostReply(Err(format!("{changed}{PRIVATE}"))),
            "请检查原窗口",
        ),
        (HostReply(Err(eaclip::UNCONFIRMED.into())), "未重复提交"),
        (
            ExecutionOutcome::Failed {
                message: PRIVATE.into(),
            },
            "未能启动",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let invocation = index as u64 + 1;
        pending.panel_accepted(7, invocation, PanelDirect::FileMenu);
        let event = host(7, invocation, outcome);
        let notice = pending.panel_reply(&event).unwrap().unwrap_err();
        check(notice, HitSource::Panel, "文件菜单", hint);
        assert!(pending.panel_reply(&event).is_none());
        assert!(pending.host_reply(&event).is_none());
    }
}

#[test]
fn copy_draft_rejections_keep_only_the_sanitized_reason() {
    use eaclip::collect_copy::{BUSY, EMPTY, FOCUS, HOST_VERSION, UNSAFE};
    let mut pending = Pending::default();
    for (error, hint) in [
        (BUSY, BUSY),
        (EMPTY, EMPTY),
        (FOCUS, FOCUS),
        (HOST_VERSION, HOST_VERSION),
        (UNSAFE, UNSAFE),
        (eaclip::UNCONFIRMED, "复制结果未知"),
        (eaclip::INCOMPATIBLE, "复制结果未知"),
        (PRIVATE, "请检查原窗口"),
    ] {
        pending.host_accepted(7, 34, Verb::CollectCopy, Wheel);
        let reply = host(7, 34, HostReply(Err(error.into())));
        check(
            pending.host_reply(&reply).unwrap(),
            Wheel,
            "复制选区收藏",
            hint,
        );
        assert!(pending.host_reply(&reply).is_none());
    }
}

#[test]
fn same_id_across_executors_and_rejections_keep_the_accepted_sources() {
    let mut pending = Pending::default();
    pending.browser_accepted(7, BrowserCall::new(&CopyUrl, Wheel).unwrap());
    pending.host_accepted(7, 31, Verb::FileMenu, Input);
    let rejected = BrowserCall::new(&CopyMarkdown, Input).unwrap().rejected();
    check(rejected, Input, CopyMarkdown.label(), "未提交");
    let clip = PluginActionRef::eaclip(Verb::ClipToggle);
    check(
        host_rejection(&clip, Wheel).unwrap(),
        Wheel,
        "剪贴板历史",
        "未提交",
    );

    let started = BrowserEvent {
        id: 7,
        outcome: BrowserOutcome::Started,
    };
    assert!(pending.browser_reply(&started).is_none());
    let fail = |id, n| host(id, n, HostReply(Err(eaclip::UNCONFIRMED.into())));
    assert!(pending.host_reply(&fail(8, 31)).is_none());
    assert!(pending.host_reply(&fail(7, 30)).is_none());
    assert!(pending
        .host_reply(&host(7, 31, ExecutionOutcome::Started { pid: 42 }))
        .is_none());
    let event = failure(7, "page_unavailable", "not_started");
    let notice = pending.browser_reply(&event).unwrap();
    check(notice, Wheel, CopyUrl.label(), "Chrome");
    assert!(pending.browser_reply(&event).is_none());
    let notice = pending.host_reply(&fail(7, 31)).unwrap();
    check(notice, Input, "文件菜单", "未重复提交");
    assert!(pending.host_reply(&fail(7, 31)).is_none());
}

#[test]
fn success_retires_only_its_own_call_and_reused_ids_get_fresh_labels() {
    let mut pending = Pending::default();
    pending.host_accepted(1, 11, Verb::ClipToggle, Wheel);
    pending.browser_accepted(1, BrowserCall::new(&CopyUrl, Input).unwrap());
    pending.browser_accepted(2, BrowserCall::new(&CopyTitleUrl, Wheel).unwrap());
    let ok = host(1, 11, HostReply(Ok(PRIVATE)));
    assert!(pending.host_reply(&ok).is_none());
    let failed = |n| {
        host(
            1,
            n,
            ExecutionOutcome::Failed {
                message: PRIVATE.into(),
            },
        )
    };
    assert!(pending.host_reply(&failed(11)).is_none());
    pending.host_accepted(1, 12, Verb::Bookmarks, Input);
    assert!(pending.host_reply(&failed(11)).is_none());
    let notice = pending.host_reply(&failed(12)).unwrap();
    check(notice, Input, "书签菜单", "未能启动");

    let done = BrowserEvent {
        id: 1,
        outcome: BrowserOutcome::Succeeded {
            output: serde_json::json!(PRIVATE),
            message: PRIVATE,
        },
    };
    assert!(pending.browser_reply(&done).is_none());
    assert!(pending
        .browser_reply(&failure(1, PRIVATE, "unknown"))
        .is_none());
    let event = failure(2, "clipboard_failed", "unknown");
    let notice = pending.browser_reply(&event).unwrap();
    check(notice, Wheel, CopyTitleUrl.label(), "写入结果未确认");
}

#[test]
fn unknown_partial_and_untrusted_failures_use_only_fixed_hints() {
    let mut pending = Pending::default();
    let command = BrowserCommand::OpenIncognito;
    for (code, effect, hint) in [
        ("focus_unconfirmed", "partial", "已打开标签页"),
        ("open_unconfirmed", "unknown", "打开结果未确认"),
        (PRIVATE, "partial", "只完成了一部分"),
        (PRIVATE, "unknown", "未重复提交"),
        (PRIVATE, PRIVATE, "未重复提交"),
    ] {
        pending.browser_accepted(8, BrowserCall::new(&command, Input).unwrap());
        let event = failure(8, code, effect);
        let notice = pending.browser_reply(&event).unwrap();
        check(notice, Input, command.label(), hint);
        assert!(pending.browser_reply(&event).is_none());
    }
    pending.host_accepted(9, 23, Verb::FileMenu, Wheel);
    let event = host(9, 23, HostReply(Err(PRIVATE.into())));
    check(
        pending.host_reply(&event).unwrap(),
        Wheel,
        "文件菜单",
        "原窗口",
    );
}

#[test]
fn desktop_menu_failure_reports_a_fixed_reason_once_without_paths() {
    let mut pending = Pending::default();
    for (error, hint) in [
        (crate::selection_actions::FILES_REQUIRED, "文件系统路径"),
        (crate::selection_actions::DESKTOP_UNCONFIRMED, "桌面选区"),
    ] {
        pending.host_accepted(1, 12, Verb::FileMenu, Wheel);
        let event = host(1, 12, HostReply(Err(error.into())));
        check(pending.host_reply(&event).unwrap(), Wheel, "文件菜单", hint);
        assert!(pending.host_reply(&event).is_none());
    }
}

#[test]
fn immediate_notices_are_limited_to_known_direct_actions() {
    let selection = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
        url: PRIVATE.into(),
    });
    let browser = ActionSpec::Browser(BrowserAction {
        command: BrowserCommand::OpenBlank,
        profile: None,
    });
    let mut reference = PluginActionRef::eaclip(Verb::FileMenu);
    let plugin = ActionSpec::Plugin(reference.clone());
    for (issue, action, source, label, hint) in [
        (Issue::Busy, &selection, Input, "搜索选中", "上次操作"),
        (Issue::Changed, &browser, Wheel, "打开空白页", "原窗口"),
        (Issue::Unavailable, &plugin, Input, "文件菜单", "EaClip"),
    ] {
        check(issue.notice(action, source).unwrap(), source, label, hint);
    }
    assert!(BrowserCall::new(&BrowserCommand::ReloadTab, Input).is_none());
    assert!(Issue::Changed
        .notice(&ActionSpec::Notification, Wheel)
        .is_none());
    for source in [HitSource::Preview, HitSource::Panel, HitSource::Search] {
        assert!(BrowserCall::new(&CopyUrl, source).is_none());
        assert!(Issue::Busy.notice(&selection, source).is_none());
        assert!(host_rejection(&reference, source).is_none());
        let mut pending = Pending::default();
        pending.host_accepted(1, 2, Verb::FileMenu, source);
        let event = host(1, 2, HostReply(Err(PRIVATE.into())));
        assert!(pending.host_reply(&event).is_none());
    }
    reference.action_version += 1;
    assert!(host_rejection(&reference, Wheel).is_none());
    assert!(Issue::Unavailable
        .notice(&ActionSpec::Plugin(reference), Input)
        .is_none());
}
