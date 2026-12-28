use super::*;
use std::sync::mpsc;

#[test]
#[ignore = "在交互桌面显示合成网页和收藏目录，不连接浏览器或 EaClip"]
fn visual_link_review() {
    let (request, decisions) = mpsc::channel();
    let (reply, folders) = mpsc::channel();
    let prompt = Prompt {
        title: "开发文档 · 事件与快捷键".into(),
        url: "https://example.test/guide/keyboard-shortcuts?platform=windows&lang=zh-CN#customize"
            .into(),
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

#[cfg(windows)]
#[test]
#[ignore = "独立隐藏 GPUI 窗口，仅使用合成的网页和文件夹消息"]
fn hidden_link_review_confirms_only_the_chosen_destination() {
    let (request, decisions) = mpsc::channel();
    let (reply, inbox) = mpsc::channel();
    let prompt = Prompt {
        title: "长".repeat(2100),
        url: "https://example.test/a?q=1#片段".into(),
        request,
        folders: inbox,
    };
    gpui::Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let handle = open_window(prompt, false, cx).unwrap();
            cx.spawn(async move |cx| {
                let _ = handle.update(cx, |review, window, cx| {
                    if review.title.read(cx).text_ref().chars().count() != 2100 {
                        review.cancel(window);
                        return;
                    }
                    review
                        .title
                        .update(cx, |input, cx| input.set_text("编辑后", cx));
                    let enter = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("enter").unwrap(),
                        is_held: false,
                    };
                    review.key_down(&enter, window, cx);
                    review.browse(window, cx);
                });
                let _ = reply.send(Ok(folders()));
                for _ in 0..80 {
                    cx.background_executor()
                        .timer(Duration::from_millis(25))
                        .await;
                    let waiting = handle.update(cx, |review, window, cx| {
                        if review.form.folders.is_none() {
                            return true;
                        }
                        review.select(Some(1), window, cx);
                        review.save(window, cx);
                        false
                    });
                    if !matches!(waiting, Ok(true)) {
                        break;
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
}
