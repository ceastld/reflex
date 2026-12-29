use super::*;
use gpui::{Application, WindowOptions};
use omnitrigger_windows::PanelKey as Navigation;
use std::sync::mpsc::{self, Receiver};

const TOOLS: [PanelTool; 9] = [
    PanelTool::SearchToggle,
    PanelTool::Bookmarks,
    PanelTool::ReopenList,
    PanelTool::OpenFavorites,
    PanelTool::SearchFavorites,
    PanelTool::NewNote,
    PanelTool::CollectSelection,
    PanelTool::SavePageLink,
    PanelTool::SaveSelectedFiles,
];

fn context_for(tool: PanelTool) -> PanelContext {
    let mut context = direct_context();
    context.target.foreground.role = omnitrigger_core::WindowRole::Application;
    if tool == PanelTool::SavePageLink {
        context.target.foreground.process = Some("chrome.exe".into());
    }
    context
}

#[test]
fn panel_tool_targets_exclude_non_browser_and_non_file_windows() {
    use omnitrigger_core::WindowRole;
    let target = |process: &str, role| PanelApplication {
        process: Some(process.into()),
        role,
    };
    let file = PanelTool::SaveSelectedFiles;
    let web = PanelTool::SavePageLink;
    for role in [
        WindowRole::Application,
        WindowRole::Desktop,
        WindowRole::Taskbar,
        WindowRole::Unknown,
    ] {
        let explorer = target("Explorer.EXE", role);
        let chrome = target("Chrome.EXE", role);
        assert_eq!(
            web.target_issue(&chrome).is_none(),
            role == WindowRole::Application
        );
        assert_eq!(
            file.target_issue(&explorer).is_none(),
            matches!(role, WindowRole::Application | WindowRole::Desktop)
        );
        assert!(web.target_issue(&explorer).is_some());
        assert!(file.target_issue(&chrome).is_some());
        for tool in [file, web] {
            assert!(tool.target_issue(&target("chrome.exe.exe", role)).is_some());
            assert!(tool.target_issue(&PanelApplication::default()).is_some());
        }
    }
}

#[test]
fn menu_positions_and_aliases_have_one_explicit_destination() {
    assert_eq!(PanelTool::ALL, TOOLS);
    for (tool, alias) in TOOLS.into_iter().zip([
        "jhss", "sqcd", "cklb", "dksc", "sssc", "xjbj", "xzsc", "wysc", "wjsc",
    ]) {
        assert_eq!(tool.alias(), alias);
        assert_eq!(PanelDirect::Tool(tool).label(), tool.verb().wheel_label());
        assert_eq!(
            TOOLS
                .iter()
                .filter(|item| item.alias().contains(alias))
                .count(),
            1
        );
    }
    assert_eq!(
        PanelTool::CollectSelection.verb(),
        crate::eaclip::Verb::CollectSelection
    );
}

fn open_tools(
    panel: &mut TriggerPanel,
    tool: PanelTool,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    panel.update_items(panel.items.clone(), context_for(tool), None, cx);
    panel.present(window, cx);
    panel.toggle_tools(cx);
    assert!(panel.tools_open && panel.tool_selection.is_none());
    assert_eq!(panel.tool_results(), TOOLS);
}

fn assert_tool(request: PanelRequest, expected: PanelTool) {
    let PanelRequest::Direct(PanelDirect::Tool(actual), target, 7) = request else {
        panic!("工具页只能提交本次呼出的直连工具");
    };
    assert_eq!(actual, expected);
    let original = context_for(expected).target;
    assert_eq!(target.foreground, original.foreground);
    assert_eq!(target.pointer, original.pointer);
}

fn check_tool_keys(
    panel: &mut TriggerPanel,
    rx: &Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    for (index, tool) in TOOLS.into_iter().enumerate() {
        open_tools(panel, tool, window, cx);
        panel.navigation_key(Navigation::Enter, window, cx);
        assert!(panel.is_visible() && rx.try_recv().is_err());
        let key = Navigation::Digit(index as u8 + 1);
        panel.navigation_key(key, window, cx);
        panel.navigation_key(key, window, cx);
        assert_tool(rx.try_recv().unwrap(), tool);
        assert!(!panel.is_visible() && rx.try_recv().is_err());
    }

    open_tools(panel, PanelTool::Bookmarks, window, cx);
    panel.navigation_key(Navigation::Down, window, cx);
    panel.navigation_key(Navigation::Right, window, cx);
    assert_eq!(panel.tool_selection, Some(1));
    drop(panel.body(cx));
    drop(panel.footer(true));
    for key in ["enter", "1"] {
        panel.key_down(
            &KeyDownEvent {
                keystroke: Keystroke::parse(key).unwrap(),
                is_held: true,
            },
            window,
            cx,
        );
    }
    assert!(rx.try_recv().is_err());
    panel.navigation_key(Navigation::Enter, window, cx);
    assert_tool(rx.try_recv().unwrap(), PanelTool::Bookmarks);

    for (query, tool) in [
        ("笔记", PanelTool::NewNote),
        ("xzsc", PanelTool::CollectSelection),
    ] {
        open_tools(panel, tool, window, cx);
        panel.navigation_key(Navigation::Down, window, cx);
        // 输入通知未到时，不能使用先前选中的工具，也不能落入同名旧卡。
        panel
            .search
            .update(cx, |input, cx| input.set_text(query, cx));
        panel.navigation_key(Navigation::Enter, window, cx);
        assert_eq!(panel.tool_results(), [tool]);
        assert!(panel.tool_selection.is_none() && rx.try_recv().is_err());
        panel.navigation_key(Navigation::Digit(2), window, cx);
        assert!(rx.try_recv().is_err());
        panel.navigation_key(Navigation::Digit(1), window, cx);
        assert_tool(rx.try_recv().unwrap(), tool);
    }

    open_tools(panel, PanelTool::SearchToggle, window, cx);
    panel
        .search
        .update(cx, |input, cx| input.set_text("wjcd", cx));
    for key in [Navigation::Enter, Navigation::Digit(1), Navigation::Escape] {
        panel.navigation_key(key, window, cx);
    }
    assert!(panel.tools_open && panel.search.read(cx).text_ref().is_empty());
    panel.navigation_key(Navigation::Escape, window, cx);
    assert!(!panel.tools_open && panel.is_visible() && rx.try_recv().is_err());
    panel.navigation_key(Navigation::Escape, window, cx);
    assert!(!panel.is_visible() && matches!(rx.try_recv(), Ok(PanelRequest::Close)));

    // 普通页的数字仍选择原卡片。
    panel.present(window, cx);
    panel.navigation_key(Navigation::Digit(1), window, cx);
    assert!(
        matches!(rx.try_recv(), Ok(PanelRequest::Run(b, _, 7)) if *b == panel.items[0].binding)
    );
    assert!(rx.try_recv().is_err());
}

fn check_tool_refresh(
    panel: &mut TriggerPanel,
    rx: &Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    let search = PanelTool::SearchToggle;
    open_tools(panel, search, window, cx);
    panel.press_tool(search, 7);
    assert!(panel.take_tool(PanelTool::Bookmarks, 7).is_none());
    panel.press_tool(search, 7);
    assert!(panel.take_tool(search, 8).is_none());
    panel.press_tool(search, 7);
    assert_tool(panel.take_tool(search, 7).unwrap(), search);
    assert!(panel.take_tool(search, 7).is_none());

    panel.press_tool(search, 7);
    panel.present(window, cx);
    assert!(!panel.tools_open && panel.tool_press.is_none());
    panel.toggle_tools(cx);
    assert!(panel.take_tool(search, 7).is_none());
    panel.press_tool(search, 7);
    let mut next = context_for(search);
    next.generation = 8;
    next.direct.as_mut().unwrap().generation = 8;
    panel.update_items(panel.items.clone(), next, None, cx);
    assert!(panel.take_tool(search, 7).is_none());

    for (digit, tool) in [
        (1, search),
        (8, PanelTool::SavePageLink),
        (9, PanelTool::SaveSelectedFiles),
    ] {
        open_tools(panel, tool, window, cx);
        if tool == search {
            panel.navigation_key(Navigation::Down, window, cx);
            assert_eq!(panel.tool_selection, Some(0));
        }
        panel.press_tool(tool, 7);
        assert_eq!(panel.tool_press, Some((tool, 7)));
        let mut context = context_for(tool);
        let buttons = context.direct.as_mut().unwrap();
        match tool {
            PanelTool::SavePageLink => buttons.connector = false,
            PanelTool::SaveSelectedFiles => buttons.review_busy = true,
            _ => buttons.busy = true,
        }
        panel.update_items(panel.items.clone(), context, None, cx);
        assert!(panel.take_tool(tool, 7).is_none());
        assert!(panel.tool_selection.is_none());
        panel.navigation_key(Navigation::Digit(digit), window, cx);
        drop(panel.body(cx));
        // 普通命令与收藏核对独立繁忙，不误锁另一组。
        if tool != PanelTool::SavePageLink {
            let other = if tool == search {
                PanelTool::SaveSelectedFiles
            } else {
                search
            };
            panel.press_tool(other, 7);
            assert_tool(panel.take_tool(other, 7).unwrap(), other);
        }
        panel.press_tool(tool, 7);
        panel.update_items(panel.items.clone(), context_for(tool), None, cx);
        assert!(panel.take_tool(tool, 7).is_none());
        panel.navigation_key(Navigation::Enter, window, cx);
        assert!(panel.tools_open && panel.is_visible() && rx.try_recv().is_err());
    }
    panel.press_tool(search, 7);
    let mut missing = context_for(search);
    missing.direct = None;
    panel.update_items(panel.items.clone(), missing, None, cx);
    assert!(panel.take_tool(search, 7).is_none());
    panel.navigation_key(Navigation::Digit(1), window, cx);
    assert!(panel.is_visible() && rx.try_recv().is_err());
    panel.present(window, cx);
    panel.toggle_tools(cx);
    assert!(!panel.tools_open);
}

#[test]
#[ignore = "独立隐藏面板，仅核对合成请求，不连接 EaClip 或模拟输入"]
fn isolated_eaclip_tools() {
    let (done, verified) = mpsc::channel();
    Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let (requests, rx) = mpsc::sync_channel(8);
            // 每个数字下都有可执行的普通旧卡，能发现工具失效时误用旧卡的情况。
            let cards = (1..=9)
                .map(|id| {
                    let mut card = super::direct_search::legacy_card(id, PanelDirect::FileMenu);
                    card.title = "笔记 xzsc wjcd".into();
                    card.binding.message = card.title.clone();
                    card
                })
                .collect();
            let options = WindowOptions {
                show: false,
                focus: false,
                ..Default::default()
            };
            let handle = cx
                .open_window(options, |window, cx| {
                    cx.new(|cx| {
                        TriggerPanel::new(
                            cards,
                            direct_context(),
                            requests,
                            UiWake::new(),
                            window,
                            cx,
                        )
                    })
                })
                .unwrap();
            handle
                .update(cx, |panel, window, cx| {
                    check_tool_keys(panel, &rx, window, cx);
                    check_tool_refresh(panel, &rx, window, cx);
                })
                .unwrap();
            done.send(()).unwrap();
            cx.quit();
        });
    verified.recv().unwrap();
}
