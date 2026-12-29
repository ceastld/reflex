use super::*;
use content::{preview_path, preview_url};
use std::sync::mpsc;
use unicode_width::UnicodeWidthStr;

#[test]
#[ignore = "在交互桌面显示合成网页和收藏目录，不连接浏览器或 EaClip"]
fn visual_link_review() {
    let (request, decisions) = mpsc::channel();
    let (reply, folders) = mpsc::channel();
    let prompt = Prompt {
        subject: Subject::Link {
            title: "开发文档 · 事件与快捷键".into(),
            url: "https://example.test/guide/keyboard-shortcuts?platform=windows&lang=zh-CN#customize"
                .into(),
        },
        request,
        folders,
    };
    gpui::Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let handle = open(prompt, cx).unwrap();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = handle.update(cx, |review, w, cx| review.browse(w, cx));
                let items = (1..=13)
                    .map(|n| Folder {
                        id: format!("item-{n}"),
                        label: format!("资料 / 开发文档 / 参考 {n}"),
                    })
                    .collect();
                let _ = reply.send(Ok(items));
                cx.background_executor().timer(Duration::from_secs(6)).await;
                let _ = handle.update(cx, |review, w, _| review.cancel(w));
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(matches!(decisions.try_recv(), Ok(Decision::LoadFolders)));
    assert!(matches!(decisions.try_recv(), Ok(Decision::Cancel)));
    assert!(decisions.try_recv().is_err());
}

fn form() -> (Form, Receiver<Decision>) {
    let (request, decisions) = mpsc::channel();
    (Form::new(request), decisions)
}

fn folders() -> Vec<Folder> {
    ["甲 / 资料", "乙 / 资料"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| Folder {
            id: format!("folder-{i}"),
            label: label.into(),
        })
        .collect()
}

fn with_folders(subject: Subject) -> (Prompt, Receiver<Decision>) {
    let (request, decisions) = mpsc::channel();
    let (reply, inbox) = mpsc::channel();
    reply.send(Ok(folders())).unwrap();
    (
        Prompt {
            subject,
            request,
            folders: inbox,
        },
        decisions,
    )
}

fn file_prompt() -> (Prompt, Receiver<Decision>) {
    with_folders(Subject::Files(vec![
        r"D:\示例\设计记录\快捷键草稿.txt".into(),
        r"D:\示例\归档资料".into(),
        r"D:\示例\项目\输入设备与快捷键\测试样本\目录名称含有空格的测试项目\2026 年 12 月\使用说明.md".into(),
    ]))
}

#[test]
#[ignore = "交互桌面合成路径，60 秒内按 REFLEX_FILE_REVIEW 选择 root、folder 或 cancel"]
fn visual_file_review() {
    let expected = std::env::var("REFLEX_FILE_REVIEW").unwrap_or_else(|_| "root".into());
    let (prompt, decisions) = file_prompt();
    gpui::Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let handle = open(prompt, cx).unwrap();
            cx.spawn(async move |cx| {
                let deadline = std::time::Instant::now() + Duration::from_secs(60);
                while std::time::Instant::now() < deadline {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    if handle.update(cx, |_, _, _| ()).is_err() {
                        break;
                    }
                }
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    let mut terminal = decisions
        .try_iter()
        .filter(|d| !matches!(d, Decision::LoadFolders));
    let result = terminal.next().expect("未收到确认或取消");
    assert!(terminal.next().is_none());
    match expected.as_str() {
        "root" => assert!(matches!(result, Decision::SaveFiles { parent_id: None })),
        "folder" => assert!(
            matches!(result, Decision::SaveFiles { parent_id: Some(id) } if id == "folder-1")
        ),
        "cancel" => assert!(matches!(result, Decision::Cancel)),
        _ => panic!("请指定 root、folder 或 cancel"),
    }
}

#[test]
fn file_save_only_returns_the_destination_once_and_never_defaults_while_browsing() {
    for browse in [false, true] {
        let (mut form, rx) = form();
        if browse {
            assert!(form.browse());
            assert!(matches!(rx.try_recv(), Ok(Decision::LoadFolders)));
            assert!(!form.save_files());
            form.folders = Some(Err("读取失败".into()));
            form.select(Some(0));
            assert!(!form.save_files());
            form.select(None);
        }
        assert!(form.save_files());
        assert!(!form.save_files());
        assert!(!form.finish(Decision::Cancel));
        assert!(matches!(
            rx.try_recv(),
            Ok(Decision::SaveFiles { parent_id: None })
        ));
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
    }
}

#[test]
fn root_needs_no_lookup_and_save_is_terminal() {
    let (mut form, decisions) = form();
    for invalid in [" ", "标题\u{202e}隐藏", "标题\n", &"😀".repeat(257)] {
        assert!(!form.save(invalid));
    }
    assert!(matches!(decisions.try_recv(), Err(TryRecvError::Empty)));
    assert!(form.save("  自定标题  "));
    assert!(!form.save("重复"));
    assert!(!form.finish(Decision::Cancel));
    assert!(
        matches!(decisions.try_recv(), Ok(Decision::Save { title, parent_id: None })
        if title == "自定标题")
    );
    assert!(matches!(
        decisions.try_recv(),
        Err(TryRecvError::Disconnected)
    ));
}

#[test]
fn filtered_folder_pages_keep_original_indices_including_the_last_item() {
    let entries: Vec<_> = (0..1024)
        .map(|i| Folder {
            id: i.to_string(),
            label: format!("Group {} / {i}", i % 2),
        })
        .collect();
    let matches = matching_folders(&entries, " group 1 ");
    assert_eq!(matches[PAGE_SIZE].0, 2 * PAGE_SIZE + 1);
    assert_eq!(matches.last().unwrap().0, 1023);
}

#[test]
fn folder_lookup_is_lazy_and_identifies_the_selected_folder_once() {
    let (mut form, decisions) = form();
    assert!(form.browse());
    assert!(!form.browse());
    form.select(None);
    assert!(!form.save("加载中"));
    form.folders = Some(Ok(folders()));
    form.select(Some(3));
    assert!(!form.save("索引过期"));
    form.select(Some(1));
    assert!(!form.browse());
    assert!(!form.save("重新选择中"));
    form.select(Some(0));
    assert!(form.save("确认"));
    assert!(matches!(decisions.try_recv(), Ok(Decision::LoadFolders)));
    assert!(
        matches!(decisions.try_recv(), Ok(Decision::Save { parent_id: Some(id), .. })
        if id == "folder-0")
    );
}

#[test]
fn failed_and_empty_lists_require_explicit_root_or_cancel() {
    for reply in [Err("读取失败".to_owned()), Ok(Vec::new())] {
        let (mut form, decisions) = form();
        assert!(form.browse());
        form.folders = Some(reply);
        form.select(Some(0));
        assert!(!form.save("未选择"));
        form.select(None);
        assert!(form.save("返回根目录"));
        assert!(matches!(decisions.try_recv(), Ok(Decision::LoadFolders)));
        assert!(matches!(
            decisions.try_recv(),
            Ok(Decision::Save {
                parent_id: None,
                ..
            })
        ));
    }
    let (mut form, decisions) = form();
    assert!(form.browse());
    assert!(form.finish(Decision::Cancel));
    assert!(!form.finish(Decision::Cancel));
    assert!(matches!(decisions.try_recv(), Ok(Decision::LoadFolders)));
    assert!(matches!(decisions.try_recv(), Ok(Decision::Cancel)));
    assert!(matches!(
        decisions.try_recv(),
        Err(TryRecvError::Disconnected)
    ));
}

#[test]
fn full_url_preview_preserves_long_queries_and_fragments() {
    let url = format!("https://example.test/?q={}#中文", "a%20b".repeat(1500));
    let preview = preview_url(&url);
    assert!(preview.lines().all(|line| line.width() <= 60));
    assert_eq!(preview.replace('\n', ""), url);
    let url = "https://example.test/guide/keyboard-shortcuts?platform=windows&lang=zh-CN";
    assert!(preview_url(url).contains("?\nplatform=windows&"));
}

#[test]
fn path_preview_keeps_long_names_spaces_and_unicode_graphemes() {
    for path in [
        format!(r"D:\目录\{}\文件名含空格 01.txt", "长路径".repeat(320)),
        format!(r"C:\{}\末尾.txt", "e\u{301}".repeat(300)),
        format!(r"C:\{}\末尾.txt", "a😀".repeat(300)),
    ] {
        let preview = preview_path(&path);
        assert!(preview.lines().all(|line| line.width() <= 54));
        assert!(!preview.contains("\n\u{301}"));
        assert_eq!(preview.replace('\n', ""), path);
    }
}

#[cfg(windows)]
const TYPED_URL: &str = "https://Example.test/path?q=A%20B#section";

#[cfg(windows)]
fn check_typed_input(review: &mut Review, window: &mut Window, cx: &mut Context<Review>) -> bool {
    use gpui::EntityInputHandler;

    let Content::TypedLink(fields) = &review.content else {
        return false;
    };
    let (url, title) = (fields.url.clone(), fields.title.clone());
    if !url.read(cx).focus_handle(cx).is_focused(window)
        || !url.read(cx).text_ref().is_empty()
        || !title.read(cx).text_ref().is_empty()
        || review.content.confirmation(cx).1
    {
        return false;
    }
    for invalid in [
        "https://example.test/\n",
        " https://example.test",
        "https://example.test/\t",
        "file:///local",
    ] {
        url.update(cx, |input, cx| {
            let len = input.text_ref().encode_utf16().count();
            input.replace_text_in_range(Some(0..len), invalid, window, cx);
        });
        if url.read(cx).text_ref() != invalid || review.content.confirmation(cx).1 {
            return false;
        }
        review.save(window, cx);
    }
    url.update(cx, |input, cx| {
        input.set_text("", cx);
        input.replace_and_mark_text_in_range(None, TYPED_URL, None, window, cx);
    });
    if review.content.confirmation(cx).1 {
        return false;
    }
    review.save(window, cx);
    url.update(cx, |input, cx| input.unmark_text(window, cx));
    if !review.content.confirmation(cx).1 {
        return false;
    }
    // 从有效网址整段粘贴超限文本，不能留下可提交的前缀，也不能提交旧网址。
    let over = format!("{TYPED_URL}{}", "😀".repeat(4096));
    url.update(cx, |input, cx| {
        input.replace_text_in_range(Some(0..TYPED_URL.len()), &over, window, cx);
    });
    if !url.read(cx).edit_rejected() || review.content.confirmation(cx).1 {
        return false;
    }
    review.save(window, cx);
    url.update(cx, |input, cx| input.set_text(TYPED_URL, cx));
    for invalid in ["  ", "标题\n", &"😀".repeat(257)] {
        title.update(cx, |input, cx| input.set_text(invalid.to_owned(), cx));
        if review.content.confirmation(cx).1 {
            return false;
        }
        review.save(window, cx);
    }
    title.update(cx, |input, cx| {
        input.set_text("", cx);
        input.replace_and_mark_text_in_range(None, "自定标题", None, window, cx);
    });
    if review.content.confirmation(cx).1 {
        return false;
    }
    review.save(window, cx);
    title.update(cx, |input, cx| input.unmark_text(window, cx));
    review.form.request.is_some() && review.content.confirmation(cx).1
}

#[cfg(windows)]
#[test]
#[ignore = "独立隐藏 GPUI 窗口，仅使用合成的网页、手填网址、路径和收藏文件夹消息"]
fn hidden_link_review_confirms_only_the_chosen_destination() {
    let (request, decisions) = mpsc::channel();
    let (reply, inbox) = mpsc::channel();
    let prompt = Prompt {
        subject: Subject::Link {
            title: "长".repeat(2100),
            url: "https://example.test/a?q=1#片段".into(),
        },
        request,
        folders: inbox,
    };
    let (files, saved) = file_prompt();
    let (cancel, cancelled) = file_prompt();
    let (typed, typed_result) = with_folders(Subject::TypedLink);
    let (root, root_result) = with_folders(Subject::TypedLink);
    gpui::Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let handle = open_window(prompt, false, cx).unwrap();
            let files = open_window(files, false, cx).unwrap();
            let cancel = open_window(cancel, false, cx).unwrap();
            let root = open_window(root, false, cx).unwrap();
            let typed = open_window(typed, false, cx).unwrap();
            cx.spawn(async move |cx| {
                let _ = root.update(cx, |review, window, cx| {
                    if let Content::TypedLink(fields) = &review.content {
                        fields
                            .url
                            .update(cx, |input, cx| input.set_text(TYPED_URL, cx));
                    }
                    review.save(window, cx);
                    review.save(window, cx);
                });
                let _ = typed.update(cx, |review, window, cx| {
                    if !check_typed_input(review, window, cx) {
                        review.cancel(window);
                        return;
                    }
                    review.browse(window, cx);
                    review.save(window, cx);
                });
                let _ = handle.update(cx, |review, window, cx| {
                    let Content::Link { title, .. } = &review.content else {
                        review.cancel(window);
                        return;
                    };
                    if title.read(cx).text_ref().chars().count() != 2100 {
                        review.cancel(window);
                        return;
                    }
                    title.update(cx, |input, cx| input.set_text("编辑后", cx));
                    let enter = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("enter").unwrap(),
                        is_held: false,
                    };
                    review.key_down(&enter, window, cx);
                    review.browse(window, cx);
                });
                let _ = cancel.update(cx, |review, window, cx| {
                    let escape = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("escape").unwrap(),
                        is_held: false,
                    };
                    review.key_down(&escape, window, cx);
                });
                let _ = files.update(cx, |review, window, cx| {
                    let (label, enabled) = review.content.confirmation(cx);
                    if !matches!(&review.content, Content::Files(paths) if paths.len() == 3)
                        || !enabled
                        || label.as_ref() != "收藏 3 项"
                    {
                        review.cancel(window);
                        return;
                    }
                    review.browse(window, cx);
                    review.save(window, cx);
                });
                let _ = reply.send(Ok(folders()));
                for (view, index) in [(handle, 1), (files, 0), (typed, 1)] {
                    for _ in 0..80 {
                        cx.background_executor()
                            .timer(Duration::from_millis(25))
                            .await;
                        let waiting = view.update(cx, |review, window, cx| {
                            if review.form.folders.is_none() {
                                return true;
                            }
                            review.select(Some(index), window, cx);
                            review.save(window, cx);
                            false
                        });
                        if !matches!(waiting, Ok(true)) {
                            break;
                        }
                    }
                }
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(matches!(decisions.try_recv(), Ok(Decision::LoadFolders)));
    assert!(
        matches!(decisions.try_recv(), Ok(Decision::Save { title, parent_id: Some(id) })
        if title == "编辑后" && id == "folder-1")
    );
    assert!(decisions.try_recv().is_err());
    assert!(matches!(saved.try_recv(), Ok(Decision::LoadFolders)));
    assert!(
        matches!(saved.try_recv(), Ok(Decision::SaveFiles { parent_id: Some(id) }) if id == "folder-0")
    );
    assert!(saved.try_recv().is_err());
    assert!(matches!(cancelled.try_recv(), Ok(Decision::Cancel)));
    assert!(cancelled.try_recv().is_err());
    assert!(
        matches!(root_result.try_recv(), Ok(Decision::SaveTyped { title, url, parent_id: None })
        if title == "example.test" && url == TYPED_URL)
    );
    assert!(root_result.try_recv().is_err());
    assert!(matches!(typed_result.try_recv(), Ok(Decision::LoadFolders)));
    assert!(
        matches!(typed_result.try_recv(), Ok(Decision::SaveTyped { title, url, parent_id: Some(id) })
        if title == "自定标题" && url == TYPED_URL && id == "folder-1")
    );
    assert!(typed_result.try_recv().is_err());
}
