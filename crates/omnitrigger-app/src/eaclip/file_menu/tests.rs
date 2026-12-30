use super::*;
use crate::selection_actions::{
    synthetic_menu_selection as selection, FOLDER_AMBIGUOUS, MENU_TIMEOUT,
};
use std::cell::RefCell;

const FIRST: &str = r"D:\示例\a.txt";
const SECOND: &str = r"D:\示例\b 文件.txt";

fn folder(paths: &[&str]) -> Option<MenuSelection> {
    Some(selection(Some(r"D:\示例"), paths, false))
}

#[test]
fn search_and_panel_buttons_can_open_a_plain_menu_but_bindings_reject_reflex() {
    use crate::HitSource;
    for source in [HitSource::Search.into(), InvocationSource::PanelButton] {
        with_selection(
            42,
            || read_selection(true, source, || panic!("不读取 Reflex 选区")),
            || Ok(()),
            |_, body| {
                assert_eq!(body["line"], "menu file");
                assert_eq!(body["context"]["targetWindowHandle"], 42);
                Ok(())
            },
        )
        .unwrap();
        let mut reads = [Ok(folder(&[FIRST])), Err(MENU_TIMEOUT.into())].into_iter();
        let result = with_selection(
            42,
            || read_selection(false, source, || reads.next().unwrap()),
            || Ok(()),
            |_, _| panic!("资源管理器复核失败不可降级到普通菜单"),
        );
        assert_eq!(result.unwrap_err(), MENU_TIMEOUT);
        assert_eq!(reads.len(), 0);
    }
    for source in [
        HitSource::Panel,
        HitSource::Wheel,
        HitSource::Input,
        HitSource::Preview,
    ] {
        let result = with_selection(
            42,
            || read_selection(true, source.into(), || panic!("不读取 Reflex 选区")),
            || -> Result<(), String> { panic!("普通绑定不能从 Reflex 启动宿主") },
            |_, _| panic!("不可提交"),
        );
        assert_eq!(result.unwrap_err(), MENU_WRONG_WINDOW);
    }
}

#[test]
fn workspace_button_never_reads_paths_and_requires_reflex_before_and_after_connect() {
    for (before, after) in [(false, false), (true, false), (true, true)] {
        let mut checks = [before, after].into_iter();
        let mut connected = false;
        let mut sent = false;
        let result = with_selection(
            42,
            || {
                read_selection(
                    checks.next().unwrap(),
                    InvocationSource::WorkspaceButton,
                    || panic!("工作区按钮不读取任何窗口的选区"),
                )
            },
            || {
                connected = true;
                Ok(())
            },
            |_, body| {
                sent = true;
                assert_eq!(body["line"], "menu file");
                assert_eq!(body["context"]["targetWindowHandle"], 42);
                Ok(())
            },
        );
        assert_eq!(connected, before);
        assert_eq!(sent, before && after);
        if sent {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err(), MENU_TARGET_CHANGED);
        }
    }
}

#[test]
fn selection_is_captured_before_connect_and_checked_again_just_before_one_send() {
    let steps = RefCell::new(Vec::new());
    with_selection(
        42,
        || {
            steps.borrow_mut().push("read");
            Ok(folder(&[FIRST, SECOND]))
        },
        || {
            steps.borrow_mut().push("connect");
            Ok(9)
        },
        |host, body| {
            steps.borrow_mut().push("submit");
            assert_eq!(host, 9);
            assert_eq!(body["context"]["targetWindowHandle"], 42);
            assert_eq!(
                body["line"],
                r#"menu file --files "D:\示例\a.txt;D:\示例\b 文件.txt""#
            );
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(steps.into_inner(), ["read", "connect", "read", "submit"]);
}

#[test]
fn switching_away_during_host_start_does_not_read_another_selection_or_send() {
    let mut reads = 0;
    let active = std::cell::Cell::new(true);
    let result = with_selection(
        42,
        || {
            reads += 1;
            Ok(folder(&[FIRST]))
        },
        || {
            super::super::wait_for_listener(
                true,
                &|| {
                    active
                        .get()
                        .then_some(())
                        .ok_or_else(|| MENU_TARGET_CHANGED.to_owned())
                },
                |_| Ok(None),
                || Ok(false),
                || Ok(()),
                || Ok(()),
                || {
                    assert!(active.replace(false));
                    Ok(())
                },
            )
        },
        |_, _| panic!("取消后不提交菜单"),
    );
    assert_eq!(result.unwrap_err(), MENU_TARGET_CHANGED);
    assert_eq!(reads, 1);
}

#[test]
fn folder_tab_source_selection_order_and_empty_transitions_veto_the_whole_request() {
    for (before, after) in [
        (folder(&[FIRST]), folder(&[SECOND])),
        (folder(&[FIRST]), folder(&[])),
        (folder(&[]), folder(&[FIRST])),
        (folder(&[FIRST, SECOND]), folder(&[FIRST])),
        (folder(&[FIRST, SECOND]), folder(&[SECOND, FIRST])),
        (
            folder(&[]),
            Some(selection(Some(r"D:\另一标签"), &[], false)),
        ),
        (folder(&[FIRST]), Some(selection(None, &[FIRST], true))),
        (
            Some(selection(None, &[FIRST], true)),
            Some(selection(None, &[SECOND], true)),
        ),
        (None, folder(&[])),
        (folder(&[]), None),
    ] {
        let mut reads = [before, after].into_iter();
        let result = with_selection(
            62,
            || Ok(reads.next().unwrap()),
            || Ok(()),
            |_, _| panic!("发生变化时不能提交菜单"),
        );
        assert_eq!(result.unwrap_err(), SELECTION_CHANGED);
        assert_eq!(reads.len(), 0);
    }
}

#[test]
fn empty_and_ordinary_sources_never_reuse_paths() {
    for desktop in [None, Some(false), Some(true)] {
        with_selection(
            62,
            || Ok(desktop.map(|d| selection(None, &[], d))),
            || Ok(()),
            |_, body| {
                assert_eq!(body["line"], "menu file");
                assert_eq!(body["context"]["targetWindowHandle"], 62);
                Ok(())
            },
        )
        .unwrap();
    }
}

#[test]
fn invalid_or_unconfirmed_first_selection_never_starts_a_host() {
    for (first, expected) in [
        (Err(FOLDER_AMBIGUOUS.into()), FOLDER_AMBIGUOUS),
        (
            Ok(folder(&[r"D:\bad;name.txt"])),
            super::super::PATH_DELIMITER,
        ),
        (
            Ok(folder(&[FIRST, r"D:\bad "])),
            super::super::PATH_DELIMITER,
        ),
    ] {
        let mut first = Some(first);
        let result = with_selection(
            42,
            || first.take().unwrap(),
            || -> Result<(), String> { panic!("不可提交时不启动宿主") },
            |_, _| panic!("不应回退到普通菜单"),
        );
        assert_eq!(result.unwrap_err(), expected);
    }
}

#[test]
fn second_read_failure_and_unknown_submission_do_not_retry_or_send_a_plain_menu() {
    let mut reads = [Ok(folder(&[FIRST])), Err(MENU_TIMEOUT.into())].into_iter();
    assert_eq!(
        with_selection(
            42,
            || reads.next().unwrap(),
            || Ok(()),
            |_, _| panic!("不能丢失选区")
        )
        .unwrap_err(),
        MENU_TIMEOUT
    );
    let mut sends = 0;
    let result = with_selection(
        42,
        || Ok(folder(&[FIRST])),
        || Ok(()),
        |_, body| {
            sends += 1;
            assert!(body["line"].as_str().unwrap().contains("--files"));
            Err(super::super::UNCONFIRMED.into())
        },
    );
    assert_eq!(result.unwrap_err(), super::super::UNCONFIRMED);
    assert_eq!(sends, 1);
}
