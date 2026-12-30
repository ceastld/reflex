//! 在独立测试进程中运行，避免复用日常配置或安装输入 Hook。
use super::*;
use crate::{settings, wheels::tests::Scratch, HitSource, StartupOptions};
use std::{fs, time::Duration};

#[test]
#[ignore = "需要交互式 Windows 桌面和 Node.js，单独运行本测试"]
fn search_dispatches_once_and_returns_focus() {
    let scratch = Scratch::new();
    let config = scratch.bindings();
    let package = crate::action_packages::root(&config).join("search-test");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("action.json"),
        r#"{
        "schema_version":1,"id":"search-test","name":"搜索测试","version":"1.0.0",
        "actions":[{"id":"run","title":"标记运行","version":1,"runtime":"node","entry":"main.mjs"}]
    }"#,
    )
    .unwrap();
    fs::write(package.join("main.mjs"), r#"
        import {appendFileSync} from 'node:fs';
        export default function main(ctx) {
            appendFileSync(new URL('./calls.log', import.meta.url), JSON.stringify(ctx.input) + '\n');
            return {ok:true};
        }
    "#).unwrap();
    settings::use_path(config).unwrap();
    let log = package.join("calls.log");
    let (send, receive) = std::sync::mpsc::channel();
    gpui::Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let main = open_test_workspace(cx, WindowOptions::default());
            cx.activate(true);
            cx.spawn(async move |cx| {
                let result = exercise(main, cx).await;
                send.send(result).unwrap();
                cx.update(|app| app.quit()).unwrap();
            })
            .detach();
        });
    receive.recv().unwrap().unwrap();
    assert_eq!(fs::read_to_string(log).unwrap(), "{}\n{}\n");
}

fn open_test_workspace(cx: &mut App, options: WindowOptions) -> WindowHandle<Workspace> {
    cx.open_window(options, |window, cx| {
        let handle = gpui::Window::window_handle(&*window);
        cx.new(|cx| {
            Workspace::new(
                cx,
                StartupOptions {
                    mouse_shortcuts: None,
                    wheel_input_policy: omnitrigger_core::WheelInputPolicy::Unfiltered,
                    ui_smoke: false,
                    browser_connector_settings: false,
                    appearance_settings: false,
                    text_history_page: false,
                    text_history_target: None,
                    text_history_ui_window: None,
                    panel: false,
                    wheel: None,
                    overlay_launch_target: None,
                    wheel_editor: false,
                    listen: false,
                    test_profile: Some("搜索测试".into()),
                    test_data: true,
                },
                handle,
                Err("使用系统标题栏".into()),
            )
        })
    })
    .unwrap()
}

// 输入、点击和回车留在同一次 GPUI 更新里，令输入框通知尚未送达。
// 用不可用项观察点击是否生效。整个序列不访问剪贴板，也不向宿主发出动作。
fn check_late_search_events(
    search: &mut QuickSearch,
    window: &mut Window,
    cx: &mut Context<QuickSearch>,
) {
    use crate::eaclip::Verb;
    let key = |name, is_held| KeyDownEvent {
        keystroke: gpui::Keystroke::parse(name).unwrap(),
        is_held,
    };
    search.application_refresh = ApplicationRefresh::Loading;
    let origin = search.origin_ticket.clone();
    for (term, expected) in [
        ("wjcd", Verb::FileMenu),
        ("JtBcD", Verb::ClipboardMenu),
        ("窗口菜单", Verb::WindowMenu),
        ("WbCd", Verb::TextMenu),
        ("SsJtB", Verb::SearchClipboard),
        ("ea:剪贴板搜索", Verb::SearchClipboard),
        ("JtB", Verb::ClipToggle),
        ("打开剪贴板历史", Verb::ClipShow),
    ] {
        let old = Destination::EaClipUnavailable {
            verb: Verb::CollectSelection,
            reason: "上一轮",
        };
        search.results = Results::Destinations(vec![old.clone(), old.clone()]);
        let shown = search.input_revision;
        search.selected = 1;
        search.fill_query(term, window, cx);
        assert_ne!(shown, search.input.read(cx).edit_revision());
        search.click_destination(shown, &origin, 0, &old, window, cx);
        assert_eq!(search.selected, 1);
        search.key_down(&key("enter", true), window, cx);
        assert_eq!(search.selected, 1);
        search.key_down(&key("enter", false), window, cx);
        assert_eq!(search.input_revision, search.input.read(cx).edit_revision());
        assert_eq!(search.selected, 0);
        let Results::Destinations(items) = &search.results else {
            panic!("应保留直连提示")
        };
        let notice = items[0].clone();
        assert!(
            matches!(&notice, Destination::EaClipUnavailable {verb, reason}
            if *verb == expected && reason.contains("准备"))
        );

        // 改写同一别名后，新旧结果内容相同。旧回调不能再改变当前选择。
        let stale = search.input_revision;
        search.fill_query(format!(" {term} "), window, cx);
        search.sync_input(window, cx);
        search.selected = 1;
        search.click_destination(stale, &origin, 0, &notice, window, cx);
        assert_eq!(search.selected, 1);
        search.click_destination(search.input_revision, &origin, 0, &notice, window, cx);
        assert_eq!(search.selected, 0);
    }
}

fn check_eaclip_cache(
    search: &mut QuickSearch,
    window: &mut Window,
    cx: &mut Context<QuickSearch>,
) {
    use crate::eaclip::Verb;
    let workspace = search.workspace.upgrade().unwrap();
    search.index = workspace.update(cx, |v, _| {
        assert!(v.test_data && !v.plugins.eaclip_enabled());
        v.plugin_settings_error = Some(r"D:\private\plugins.json".into());
        v.eaclip_changing = true;
        assert!(EaClipShortcuts::from_workspace(v)
            .protected_query("jtb")
            .is_none());
        v.test_data = false;
        v.eaclip_changing = false;
        let broken = SearchIndex::from_workspace(v);
        for query in [
            "JtB",
            "wjcd",
            "DKJTB",
            "jtbcd",
            "ckcd",
            "wbcd",
            "jtbss",
            "xzsc",
            "jhss",
            "ea:",
            "ea:文件",
        ] {
            assert!(matches!(broken.results(query), Results::Destinations(items)
                if matches!(items.first(), Some(Destination::EaClipUnavailable { reason, .. })
                    if reason.contains("插件设置") && !reason.contains("private"))));
        }
        v.plugin_settings_error = None;
        let disabled = SearchIndex::from_workspace(v);
        assert!(disabled.eaclip_shortcuts.protected_query("wjcd").is_none());
        disabled
    });
    search.application_refresh = ApplicationRefresh::Loading;
    search.fill_query("WjCd", window, cx);
    search.sync_input(window, cx);
    // 用不会触发动作的占位项模拟旧结果。首次启用时，即使查询未变，确认也只会刷新。
    let old = Destination::EaClipUnavailable {
        verb: Verb::ClipToggle,
        reason: "旧结果",
    };
    search.results = Results::Destinations(vec![old.clone()]);
    workspace.update(cx, |v, _| v.eaclip_changing = true);
    let origin = search.origin_ticket.clone();
    search.click_destination(search.input_revision, &origin, 0, &old, window, cx);
    assert!(matches!(&search.results, Results::Destinations(items)
        if matches!(items.first(), Some(Destination::EaClipUnavailable { verb: Verb::FileMenu, .. }))));
    workspace.update(cx, |v, _| v.eaclip_changing = false);
    search.confirm(window, cx);
    assert!(matches!(&search.results, Results::Destinations(items)
        if matches!(items.first(), Some(Destination::EaClipUnavailable { reason, .. })
            if reason.contains("未启用"))));
    for (term, expected) in [
        ("jtbcd", Verb::ClipboardMenu),
        ("ckcd", Verb::WindowMenu),
        ("wbcd", Verb::TextMenu),
        ("ssjtb", Verb::SearchClipboard),
    ] {
        assert!(
            matches!(search.index.results(term), Results::Destinations(items)
            if matches!(items.first(), Some(Destination::EaClipUnavailable { verb, reason })
                if *verb == expected && reason.contains("未启用")))
        );
    }
    workspace.update(cx, |v, _| v.test_data = true);
}

thread_local! {
    pub(super) static FIRST_ROW: std::cell::Cell<Vec<Bounds<gpui::Pixels>>> = const { std::cell::Cell::new(Vec::new()) };
    pub(super) static CHROME_BUTTON: std::cell::Cell<Option<gpui::Point<gpui::Pixels>>> = const { std::cell::Cell::new(None) };
}

// 只把合成事件交给隐藏的 GPUI 窗口，不移动系统指针或安装 Hook。
fn check_record_button_clicks(search: WindowHandle<QuickSearch>, cx: &mut gpui::AsyncApp) {
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            GetWindowThreadProcessId, IsWindowVisible, SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP,
        },
    };
    let handle = gpui::AnyWindowHandle::from(search);
    FIRST_ROW.take();
    let (hwnd, scale) = handle
        .update(cx, |_, w, cx| {
            w.draw(cx).clear();
            (HWND(search_hwnd(w).unwrap() as _), w.scale_factor())
        })
        .unwrap();
    let bounds = FIRST_ROW.take();
    assert_eq!(
        bounds.len(),
        4,
        "第一行应有图标、文字、推荐组合和录制按钮，{bounds:?}"
    );
    let preset = bounds[2].center();
    let button = bounds[3].center();
    let row = bounds[1].center();
    assert!(bounds[1].size.width > gpui::px(115.));
    let send = |position: gpui::Point<gpui::Pixels>, message| {
        let mut pid = 0;
        // 同步消息只发给本测试进程自己的隐藏搜索窗。脱离 GPUI 的可变借用后再调用。
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            assert_eq!(pid, std::process::id());
            assert!(!IsWindowVisible(hwnd).as_bool());
            let physical = |v| (f32::from(v) * scale).round() as isize;
            let point = LPARAM(physical(position.y) << 16 | physical(position.x));
            SendMessageW(
                hwnd,
                message,
                Some(WPARAM(usize::from(message == WM_LBUTTONDOWN))),
                Some(point),
            );
        }
    };
    // 第一行没有原窗口。点行会把选中项重置为 0，而点录制只会提示监听已停。
    for (start, end) in [
        (button, row),
        (row, button),
        (preset, row),
        (row, preset),
        (preset, button),
        (button, preset),
        (preset, preset),
        (button, button),
        (row, row),
    ] {
        search
            .update(cx, |v, _, _| {
                assert_eq!(v.selected, 3, "绘制后选择已改变");
                assert!(v.record_notice.is_none());
            })
            .unwrap();
        send(start, WM_LBUTTONDOWN);
        send(end, WM_LBUTTONUP);
        search
            .update(cx, |v, _, _| {
                assert_eq!(
                    v.selected,
                    if start == row && end == row { 0 } else { 3 },
                    "按下 {start:?} 松开 {end:?} 范围 {bounds:?}"
                );
                let notice = v.record_notice.take();
                assert_eq!(
                    notice.is_some(),
                    start == end && start != row,
                    "按下 {start:?} 松开 {end:?} 范围 {bounds:?}"
                );
                if let Some(notice) = notice {
                    assert!(notice.starts_with(if start == preset {
                        "未创建草稿"
                    } else {
                        "未录制"
                    }));
                }
                v.selected = 3;
            })
            .unwrap();
    }
    // 在按下与松开之间使同一位置换成别的动作，旧按下不能配对到新结果。
    for pressed in [button, preset, row] {
        send(pressed, WM_LBUTTONDOWN);
        search
            .update(cx, |v, w, cx| {
                v.fill_query("jtb", w, cx);
                v.sync_input(w, cx);
                v.selected = 1;
            })
            .unwrap();
        handle.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
        send(pressed, WM_LBUTTONUP);
        search
            .update(cx, |v, w, cx| {
                assert!(v.record_notice.is_none());
                assert_eq!(v.selected, 1, "跨查询松手不能运行新行");
                v.fill_query("ea:", w, cx);
                v.sync_input(w, cx);
                v.selected = 3;
            })
            .unwrap();
        handle.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
    }
    // 顶栏按钮只改写查询。换掉选中项之后，旧鼠标按下不能给新动作配轮盘。
    search.update(cx, |v, _, _| v.selected = 0).unwrap();
    CHROME_BUTTON.take();
    handle.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
    let point = CHROME_BUTTON.take().expect("文件菜单可以配 Chrome 轮盘");
    send(point, WM_LBUTTONDOWN);
    search.update(cx, |v, _, _| v.selected = 1).unwrap();
    handle.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
    send(point, WM_LBUTTONUP);
    search
        .update(cx, |v, w, cx| {
            assert_eq!(v.input.read(cx).text_ref(), "ea:");
            v.fill_query("wjcd", w, cx);
            v.sync_input(w, cx);
        })
        .unwrap();
    CHROME_BUTTON.take();
    handle.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
    let point = CHROME_BUTTON.take().expect("简写也可以配 Chrome 轮盘");
    send(point, WM_LBUTTONDOWN);
    send(point, WM_LBUTTONUP);
    search
        .update(cx, |v, w, cx| {
            assert_eq!(v.input.read(cx).text_ref(), "Chrome轮盘: 文件菜单");
            assert!(matches!(&v.results, Results::Destinations(items)
            if matches!(items.first(), Some(Destination::ChromeWheel { requested, .. })
                if requested == &[crate::eaclip::Verb::FileMenu])));
            assert!(v.eaclip_chrome_button(cx).is_none());
            v.fill_query("ea: fzsc", w, cx);
            v.sync_input(w, cx);
            assert!(v.eaclip_chrome_button(cx).is_none());
            v.fill_query("ea:", w, cx);
            v.sync_input(w, cx);
        })
        .unwrap();
}

fn check_eaclip_recording_search(
    main: WindowHandle<Workspace>,
    search: WindowHandle<QuickSearch>,
    cx: &mut gpui::AsyncApp,
) {
    use crate::eaclip::Verb;
    let (plugins, index) = main
        .update(cx, |v, _, _| {
            assert!(!v.listen && v.test_data);
            let plugins = v.plugins.clone();
            v.test_data = false;
            v.plugins
                .simulate_eaclip_install(Ok(semver::Version::new(0, 34, 17)));
            (plugins, SearchIndex::from_workspace(v))
        })
        .unwrap();
    let press = |held| KeyDownEvent {
        keystroke: gpui::Keystroke::parse("alt-enter").unwrap(),
        is_held: held,
    };
    search
        .update(cx, |v, w, cx| {
            v.index = index;
            v.application_refresh = ApplicationRefresh::Loading;
            v.fill_query("ea:", w, cx);
            v.sync_input(w, cx);
            let Results::Destinations(items) = &v.results else {
                panic!("ea:")
            };
            // 配置不需要原窗口。原窗口丢失时必须继续阻止运行。
            assert!(matches!(
                items[0],
                Destination::EaClipUnavailable {
                    verb: Verb::FileMenu,
                    ..
                }
            ));
            assert!(v.eaclip_record_button(0, &items[0], cx).is_some());
            drop(v.render_result(cx));
            v.selected = 1;
            v.key_down(&press(true), w, cx);
            assert!(v.record_notice.is_none());
            let shown = v.input_revision;
            let origin = v.origin_ticket.clone();
            v.request_eaclip_record(shown, &origin, 0, Verb::ClipToggle, w, cx);
            assert!(v.record_notice.is_none(), "不接受已换行的旧按钮");
            v.request_eaclip_record(shown, &origin, 0, Verb::FileMenu, w, cx);
            assert!(v.record_notice.is_some());
            assert_eq!(v.selected, 1, "录制受阻不能改变回车目标");
            v.record_notice = None;
            v.key_down(&press(false), w, cx);
            assert!(v.record_notice.is_some());
            v.record_notice = None;
            // 在观察通知之前点击上次的行，不应选到本次的动作。
            v.fill_query("wjcd", w, cx);
            v.request_eaclip_chrome(shown, &origin, 1, Verb::ClipToggle, w, cx);
            assert_eq!(v.input.read(cx).text_ref(), "wjcd");
            v.request_eaclip_record(shown, &origin, 0, Verb::FileMenu, w, cx);
            assert!(v.record_notice.is_none());
            assert_eq!(v.selected, 1);
            v.key_down(&press(false), w, cx);
            assert_eq!(v.selected, 0);
            assert!(v.record_notice.is_some());
            drop(v.render_result(cx));
            v.fill_query("ea:", w, cx);
            v.sync_input(w, cx);
            v.selected = 3;
        })
        .unwrap();
    // 阻止两个按钮提交。在隐藏窗口内只核对分派，不启动主窗口或监听。
    main.update(cx, |workspace, _, _| workspace.eaclip_busy = true)
        .unwrap();
    check_record_button_clicks(search, cx);
    main.update(cx, |workspace, _, cx| {
        workspace.eaclip_busy = false;
        workspace.eaclip_changing = true;
        search
            .update(cx, |view, window, cx| {
                let stale = view.origin_ticket.clone();
                view.renew_origin(None, workspace, window, cx);
                assert!(view.record_notice.is_none());
                assert_eq!(view.selected, 0);
                let Results::Destinations(items) = &view.results else {
                    panic!()
                };
                assert!(view.eaclip_record_button(0, &items[0], cx).is_none());
                view.request_eaclip_record(
                    view.input_revision,
                    &stale,
                    0,
                    Verb::FileMenu,
                    window,
                    cx,
                );
                assert!(view.record_notice.is_none());
            })
            .unwrap();
        assert!(!workspace.recording && workspace.pending.is_none());
        assert!(workspace.hits.is_empty() && workspace.search_invocations.is_empty());
        workspace.eaclip_changing = false;
        workspace.test_data = true;
        workspace.plugins = plugins;
    })
    .unwrap();
}

fn check_reused_search(
    main: WindowHandle<Workspace>,
    search: WindowHandle<QuickSearch>,
    cx: &mut App,
) {
    // 与复用快搜时相同的嵌套更新顺序。只模拟捕获失败，不激活窗口或读取真实前台。
    main.update(cx, |workspace, _, cx| {
        workspace.test_data = false;
        workspace.eaclip_changing = true;
        search
            .update(cx, |view, window, cx| {
                view.result_save = ResultSaveState::InProgress;
                assert!(!view.close_on_toggle(window));
                let shown = view.input_revision;
                let previous = view.origin_ticket.clone();
                view.renew_origin(None, workspace, window, cx);
                assert!(!previous.current() && view.action_target.is_none());
                let Results::Destinations(items) = &view.results else {
                    panic!()
                };
                let notice = items[0].clone();
                assert!(
                    matches!(&notice, Destination::EaClipUnavailable { reason, .. }
                if reason.contains("原窗口"))
                );

                // 文本、输入版本、结果都一致，也不能让上次呼出的回调确认这次的结果。
                let stale = view.origin_ticket.clone();
                view.selected = 1;
                view.renew_origin(None, workspace, window, cx);
                assert_eq!(view.selected, 0);
                assert_eq!(view.input_revision, shown);
                assert_eq!(view.input.read(cx).text_ref(), "WjCd");
                assert!(matches!(view.result_save, ResultSaveState::InProgress));
                view.selected = 1;
                view.click_destination(shown, &stale, 0, &notice, window, cx);
                assert_eq!(view.selected, 1);
                view.result_save = ResultSaveState::Ready;
                view.input_file_load = InputFileLoadState::InProgress;
                assert!(!view.close_on_toggle(window));
                view.input_file_load = InputFileLoadState::Ready;
                assert!(view.close_on_toggle(window));
            })
            .unwrap();
        workspace.eaclip_changing = false;
        workspace.test_data = true;
    })
    .unwrap();
}

#[test]
#[ignore = "独立隐藏 GPUI 窗口，不安装 Hook 或访问日常 EaClip"]
fn isolated_eaclip_search() {
    use crate::{eaclip::Verb, plugins::PluginActionRef, ActionSpec};
    let scratch = Scratch::new();
    settings::use_path(scratch.bindings()).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    gpui::Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let hidden = || WindowOptions { show: false, focus: false, ..Default::default() };
            let main = open_test_workspace(cx, hidden());
            let (workspace, theme, index, missing, updating) = main.update(cx, |v, _, cx| {
                // 仅在建立索引时模拟日常插件。输入搜索词不会执行任何动作。
                let original_plugins = v.plugins.clone();
                v.test_data = false;
                v.plugins.simulate_eaclip_install(Err(r"D:\private\example.exe".into()));
                let missing = ["WjCd", "DKJTB", "JtBcD", "CkCd", "WbCd", "SsJtB", "XzSc", "FzSc", "WjSc", "SdScWz"]
                    .map(|term| (SearchIndex::from_workspace(v), term, "扩展页"));
                for verb in [
                    Verb::FileMenu, Verb::ClipToggle, Verb::ClipShow, Verb::SearchToggle, Verb::NewNote,
                    Verb::ClipboardMenu, Verb::WindowMenu, Verb::TextMenu, Verb::SearchClipboard,
                    Verb::OpenFavorites, Verb::SearchFavorites, Verb::SaveSelectedLink, Verb::SaveTypedLink,
                    Verb::CollectSelection, Verb::CollectCopy, Verb::SaveSelectedFiles,
                ] {
                    let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
                    let error = v.run_search_action(action, None, cx).unwrap_err();
                    assert_eq!(error, "请在扩展页检查 EaClip。");
                }
                v.browser_connector_ui.simulate_installed(true);
                v.plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 9)));
                v.eaclip_changing = true;
                let updating = SearchIndex::from_workspace(v);
                v.eaclip_changing = false;
                let index = SearchIndex::from_workspace(v);
                v.test_data = true;
                v.browser_connector_ui.simulate_installed(false);
                v.plugins = original_plugins;
                (cx.weak_entity(), v.theme_mode, index, missing, updating)
            }).unwrap();
            let search = cx.open_window(hidden(), |window, cx| {
                let initial = index.results("");
                cx.new(|cx| QuickSearch::new(theme, workspace, index, initial, window, cx))
            }).unwrap();
            for (term, verb) in [
                ("剪贴板", Verb::ClipToggle),
                ("剪贴板历史", Verb::ClipToggle),
                ("JTB", Verb::ClipToggle),
                ("打开剪贴板", Verb::ClipShow),
                ("打开剪贴板历史", Verb::ClipShow),
                ("DkJtB", Verb::ClipShow),
                ("文件菜单", Verb::FileMenu),
                ("wjcd", Verb::FileMenu),
                ("剪贴板菜单", Verb::ClipboardMenu),
                ("JtBcD", Verb::ClipboardMenu),
                ("窗口菜单", Verb::WindowMenu),
                ("CkCd", Verb::WindowMenu),
                ("文本菜单", Verb::TextMenu),
                ("WbCd", Verb::TextMenu),
                ("搜索剪贴板", Verb::SearchClipboard),
                ("剪贴板搜索", Verb::SearchClipboard),
                ("搜索剪贴板历史", Verb::SearchClipboard),
                ("SsJtB", Verb::SearchClipboard),
                ("JtBsS", Verb::SearchClipboard),
                ("聚合搜索", Verb::SearchToggle),
                ("切换聚合搜索", Verb::SearchToggle),
                ("JhSs", Verb::SearchToggle),
                ("wysc", Verb::SavePageLink),
                ("xzlj", Verb::SaveSelectedLink),
                ("收藏选中网址", Verb::SaveSelectedLink),
                ("手动收藏网址", Verb::SaveTypedLink),
                ("SDSCWZ", Verb::SaveTypedLink),
                ("选中收藏", Verb::CollectSelection),
                ("只读文字收藏", Verb::CollectSelection),
                ("XzSc", Verb::CollectSelection),
                ("复制选区收藏", Verb::CollectCopy),
                ("fzsc", Verb::CollectCopy),
                ("收藏选中文件", Verb::SaveSelectedFiles),
                ("WJSC", Verb::SaveSelectedFiles),
                ("新建笔记", Verb::NewNote),
                ("XjBj", Verb::NewNote),
                ("搜索收藏", Verb::SearchFavorites),
                ("sssc", Verb::SearchFavorites),
                ("打开收藏", Verb::OpenFavorites),
                ("DKSC", Verb::OpenFavorites),
                ("独立剪贴板", Verb::ClipToggle),
                ("文件菜", Verb::FileMenu),
                ("SqCd", Verb::Bookmarks),
                ("CkLb", Verb::ReopenList),
                ("ea:", Verb::FileMenu),
                ("EaClip：剪贴板", Verb::ClipToggle),
                ("ea:菜单 文件", Verb::FileMenu),
                ("ea:搜索 剪贴板", Verb::SearchClipboard),
                ("ea:wbcd", Verb::TextMenu),
            ] {
                search.update(cx, |v, w, cx| v.fill_query(term.to_owned(), w, cx)).unwrap();
                search.update(cx, |v, _, _| {
                    let expected = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
                    assert_eq!(v.selected, 0);
                    assert!(matches!(&v.results, Results::Destinations(items)
                        if matches!(items.first(), Some(Destination::RunAction {action, ..}) if **action == expected)),
                        "未将 {term} 的直连动作排在第一项");
                }).unwrap();
            }
            search.update(cx, |v, w, cx| v.fill_query("ea:", w, cx)).unwrap();
            search.update(cx, |v, w, cx| {
                let Results::Destinations(items) = &v.results else { panic!("ea:") };
                assert_eq!(items.len(), 21);
                for (item, verb) in items.iter().zip([
                    Verb::FileMenu, Verb::ClipToggle, Verb::ClipboardMenu, Verb::SearchToggle,
                    Verb::SearchClipboard, Verb::TextMenu,
                ]) {
                    assert!(matches!(item, Destination::RunAction { action, .. }
                        if **action == ActionSpec::Plugin(PluginActionRef::eaclip(verb))));
                }
                v.selected = 3;
                v.fill_query("EACLiP：", w, cx);
            }).unwrap();
            search.update(cx, |v, _, _| assert_eq!(v.selected, 0)).unwrap();
            for (term, hint) in [
                ("选中收藏", "不发送 Ctrl+C"),
                ("复制选区收藏", "会改写剪贴板"),
                ("收藏选中文件", "核对后只收藏路径"),
                ("手动收藏网址", "手动输入网址，确认后保存链接"),
            ] {
                search.update(cx, |v, w, cx| {
                    let mut binding = settings::defaults().remove(0);
                    binding.message = term.into();
                    v.index.triggers = vec![SearchTrigger::from_binding(&binding)];
                    v.fill_query(term, w, cx);
                }).unwrap();
                search.update(cx, |v, w, cx| {
                    let Results::Destinations(items) = &v.results else { panic!("{term}") };
                    assert!(matches!(items.first(), Some(Destination::RunAction { provider, .. })
                        if provider.contains(hint)));
                    v.selected = items.iter().position(|item| matches!(item, Destination::Trigger(_))).unwrap();
                    v.fill_query(format!(" {term} "), w, cx);
                }).unwrap();
                search.update(cx, |v, _, _| assert_eq!(v.selected, 0)).unwrap();
            }
            let updating = search.update(cx, |v, w, cx| {
                let ready = std::mem::replace(&mut v.index, updating);
                check_late_search_events(v,w,cx);
                std::mem::replace(&mut v.index, ready)
            }).unwrap();
            let mut no_target = search.update(cx, |v, _, _| {
                std::mem::take(&mut v.index)
            }).unwrap();
            no_target.eaclip_shortcuts.missing_target();
            for (index, term, hint) in missing.into_iter().chain([
                (updating, "文件菜单", "准备"),
                (no_target, "JTB", "原窗口"),
            ]) {
                search.update(cx, |v, w, cx| {
                    v.index = index;
                    // 合成索引刷新，整个测试不查询 Windows 应用目录。
                    v.application_refresh = ApplicationRefresh::Loading;
                    v.fill_query(term.to_owned(), w, cx);
                }).unwrap();
                search.update(cx, |v, w, cx| {
                    let query = v.input.read(cx).text();
                    assert_eq!(query, term);
                    assert!(matches!(&v.results, Results::Destinations(items)
                        if matches!(items.first(), Some(Destination::EaClipUnavailable { reason, .. })
                            if reason.contains(hint) && !reason.contains("private"))));
                    let mut binding = settings::defaults().remove(0);
                    binding.message = term.into();
                    v.index.triggers.push(SearchTrigger::from_binding(&binding));
                    v.index.applications = ApplicationIndex::Ready {
                        apps: Vec::new().into(),
                        loaded_at: std::time::Instant::now(),
                    };
                    v.application_refresh = ApplicationRefresh::Finished;
                    v.refresh_results(&query, w, cx);
                    let Results::Destinations(items) = &v.results else { panic!("{term}") };
                    assert!(matches!(items.first(), Some(Destination::EaClipUnavailable { .. })));
                    assert!(items.contains(&Destination::Trigger(binding.spec.id)));
                    let notice = items[0].clone();
                    assert_eq!(v.selected, 0);
                    v.key_down(&KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("enter").unwrap(),
                        is_held: false,
                    }, w, cx);
                    v.selected = 1;
                    v.open_destination(notice, w, cx);
                    assert_eq!(v.selected, 0);
                    assert_eq!(v.input.read(cx).text_ref(), term);
                    v.selected = 1;
                    v.fill_query(format!(" {term} "), w, cx);
                }).unwrap();
                search.update(cx, |v, _, _| assert_eq!(v.selected, 0)).unwrap();
            }
            cx.spawn(async move |cx| {
                check_eaclip_recording_search(main, search, cx);
                cx.update(|cx| {
                    search.update(cx, check_eaclip_cache).unwrap();
                    check_reused_search(main, search, cx);
                    main.update(cx, |v, _, _| {
                        assert!(v.hits.is_empty());
                        assert!(v.search_invocations.is_empty());
                        assert!(!v.executor.is_plugin_running(crate::eaclip::ID));
                    }).unwrap();
                    send.send(()).unwrap();
                    cx.quit();
                }).unwrap();
            }).detach();
        });
    receive.recv().unwrap();
}

async fn exercise(main: WindowHandle<Workspace>, cx: &mut gpui::AsyncApp) -> Result<(), String> {
    for (i, query) in ["标记运行", "动作: 标记运行"].into_iter().enumerate() {
        cx.background_executor()
            .timer(Duration::from_millis(350))
            .await;
        let (search, original) = main
            .update(cx, |v, w, cx| {
                let hwnd = search_hwnd(w).unwrap();
                if !omnitrigger_windows::is_foreground_window(hwnd) {
                    return Err("测试窗口未取得前台".to_owned());
                }
                v.open_quick_search(w, cx);
                Ok((v.quick_search.unwrap(), hwnd))
            })
            .unwrap()?;
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        search
            .update(cx, |v, w, cx| {
                v.fill_query(query.to_owned(), w, cx);
                v.refresh_results(query, w, cx);
                if !omnitrigger_windows::is_foreground_window(search_hwnd(w).unwrap()) {
                    return Err("快速搜索未取得前台".to_owned());
                }
                let Results::Destinations(items) = &v.results else {
                    return Err("缺少搜索结果".to_owned());
                };
                let Some(item @ Destination::RunAction { .. }) = items.first() else {
                    return Err(format!("未找到动作 {items:?}"));
                };
                if i == 0 {
                    let mut event = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("enter").unwrap(),
                        is_held: true,
                    };
                    v.key_down(&event, w, cx);
                    event.is_held = false;
                    v.key_down(&event, w, cx);
                } else {
                    v.open_destination(item.clone(), w, cx);
                }
                Ok(())
            })
            .unwrap()?;
        let mut done = false;
        for _ in 0..200 {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            done = main
                .update(cx, |v, _, cx| {
                    v.poll_packages(cx);
                    if v.page == Page::Actions || v.pending.is_some() {
                        return Err("误打开动作库或触发器草稿".to_owned());
                    }
                    if let Some((_, message)) = &v.action_error {
                        return Err(message.clone());
                    }
                    if let Some(hit) = v.hits.front().filter(|hit| hit.source == HitSource::Search)
                    {
                        if !hit.message.contains("搜索测试 · 标记运行") {
                            return Err(hit.message.clone());
                        }
                    }
                    Ok(v.hits.len() == i + 1 && v.search_invocations.is_empty())
                })
                .unwrap()?;
            if done {
                break;
            }
        }
        if !done || !omnitrigger_windows::is_foreground_window(original) {
            return Err(format!("未完成运行或焦点未交还 {query}"));
        }
    }
    Ok(())
}
