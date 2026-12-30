use super::*;
use gpui::{Application, WindowOptions};
use omnitrigger_windows::PanelKey as Navigation;
use std::sync::mpsc::{self, Receiver};
use PanelDirect::Tool;

const TOOLS: [PanelDirect; 18] = [
    Tool(PanelTool::SearchToggle),
    Tool(PanelTool::Bookmarks),
    Tool(PanelTool::ReopenList),
    Tool(PanelTool::OpenFavorites),
    Tool(PanelTool::SearchFavorites),
    Tool(PanelTool::NewNote),
    Tool(PanelTool::CollectSelection),
    Tool(PanelTool::SavePageLink),
    Tool(PanelTool::SaveSelectedFiles),
    PanelDirect::FileMenu,
    PanelDirect::Clipboard,
    PanelDirect::ClipShow,
    PanelDirect::ClipboardMenu,
    PanelDirect::SearchClipboard,
    PanelDirect::WindowMenu,
    PanelDirect::TextMenu,
    Tool(PanelTool::SaveSelectedLink),
    Tool(PanelTool::SaveTypedLink),
];

fn context_for(tool: PanelDirect) -> PanelContext {
    let mut context = direct_context();
    context.target.foreground.role = omnitrigger_core::WindowRole::Application;
    if tool == Tool(PanelTool::SavePageLink) {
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
    assert!(PanelDirect::tools().eq(TOOLS));
    for (tool, alias) in TOOLS.into_iter().zip([
        "jhss", "sqcd", "cklb", "dksc", "sssc", "xjbj", "xzsc", "wysc", "wjsc", "wjcd", "jtb",
        "dkjtb", "jtbcd", "ssjtb", "ckcd", "wbcd", "xzlj", "sdscwz",
    ]) {
        assert_eq!(tool.alias(), alias);
        if let Tool(item) = tool {
            assert_eq!(tool.label(), item.verb().wheel_label());
        }
        assert_eq!(TOOLS.iter().filter(|item| item.alias() == alias).count(), 1);
    }
    assert_eq!(
        PanelTool::CollectSelection.verb(),
        crate::eaclip::Verb::CollectSelection
    );
}

fn open_tools(
    panel: &mut TriggerPanel,
    tool: PanelDirect,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    panel.update_items(panel.items.clone(), context_for(tool), None, cx);
    panel.present(window, cx);
    panel.toggle_tools(cx);
    assert!(panel.tools_open && panel.tool_selection.is_none());
    assert_eq!(panel.tool_results(), TOOLS);
}

fn assert_tool(request: PanelRequest, expected: PanelDirect) {
    let PanelRequest::Direct(actual, target, 7) = request else {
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
    for (index, tool) in TOOLS.into_iter().take(9).enumerate() {
        open_tools(panel, tool, window, cx);
        panel.navigation_key(Navigation::Enter, window, cx);
        assert!(panel.is_visible() && rx.try_recv().is_err());
        let key = Navigation::Digit(index as u8 + 1);
        panel.navigation_key(key, window, cx);
        panel.navigation_key(key, window, cx);
        assert_tool(rx.try_recv().unwrap(), tool);
        assert!(!panel.is_visible() && rx.try_recv().is_err());
    }

    open_tools(panel, Tool(PanelTool::Bookmarks), window, cx);
    for digit in [0, 10, 18] {
        panel.navigation_key(Navigation::Digit(digit), window, cx);
    }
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
    assert_tool(rx.try_recv().unwrap(), Tool(PanelTool::Bookmarks));

    // 后三行没有数字快捷键，方向键能逐一到达，回车仍提交当前工具。
    let last = Tool(PanelTool::SaveTypedLink);
    open_tools(panel, last, window, cx);
    for index in 0..TOOLS.len() {
        panel.navigation_key(Navigation::Right, window, cx);
        assert_eq!(panel.tool_selection, Some(index));
    }
    drop(panel.body(cx));
    drop(panel.footer(true));
    panel.navigation_key(Navigation::Enter, window, cx);
    assert_tool(rx.try_recv().unwrap(), last);

    for (query, tool) in [
        ("笔记", Tool(PanelTool::NewNote)),
        ("xzs", Tool(PanelTool::CollectSelection)),
        ("wjc", PanelDirect::FileMenu),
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

    open_tools(panel, Tool(PanelTool::SearchToggle), window, cx);
    panel
        .search
        .update(cx, |input, cx| input.set_text("仅旧卡", cx));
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

fn filter_tools(panel: &mut TriggerPanel, query: &str, cx: &mut Context<TriggerPanel>) {
    panel
        .search
        .update(cx, |input, cx| input.set_text(query.to_owned(), cx));
    panel.set_query(query.to_owned());
}

fn check_switch_with_pending_input(
    panel: &mut TriggerPanel,
    rx: &Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    for (query, tool) in [
        ("jtbcd", PanelDirect::ClipboardMenu),
        ("xjbj", Tool(PanelTool::NewNote)),
    ] {
        panel.update_items(panel.items.clone(), context_for(tool), None, cx);
        panel.present(window, cx);
        filter_tools(panel, "wjcd", cx);
        // 普通页仍记着上次的文件菜单，输入框里已经是另一个完整别名。
        panel
            .search
            .update(cx, |input, cx| input.set_text(query, cx));
        assert!(!panel.tools_open && panel.query == "wjcd");
        panel.toggle_tools(cx);
        assert_eq!(panel.query, query);
        assert_eq!(panel.tool_results()[0], tool);
        assert_eq!(panel.tool_selection, Some(0));
        panel.navigation_key(Navigation::Enter, window, cx);
        assert_tool(rx.try_recv().unwrap(), tool);
        assert!(!panel.is_visible() && rx.try_recv().is_err());
    }
}

fn check_exact_tools(
    panel: &mut TriggerPanel,
    rx: &Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    for tool in TOOLS {
        for query in [tool.label(), tool.alias()] {
            open_tools(panel, tool, window, cx);
            filter_tools(panel, query, cx);
            assert_eq!(panel.tool_results().first(), Some(&tool), "{query}");
            assert_eq!(panel.tool_selection, Some(0), "{query}");
            assert!(panel.selected.is_none() && !panel.visible_items.is_empty());
            assert!(panel.tool_issue(tool).is_none());
            panel.press_tool(tool, 7);
            assert_tool(panel.take_tool(tool, 7).unwrap(), tool);
            assert!(panel.take_tool(tool, 7).is_none());
            panel.navigation_key(Navigation::Enter, window, cx);
            panel.navigation_key(Navigation::Enter, window, cx);
            assert_tool(rx.try_recv().unwrap(), tool);
            assert!(!panel.is_visible() && rx.try_recv().is_err());
        }
    }

    // 输入通知尚未到达时，回车也要按最新完整别名提交一次。
    for (query, tool) in [
        (" WenJianCaiDan ", PanelDirect::FileMenu),
        ("独立剪贴板", PanelDirect::Clipboard),
        ("打开剪贴板", PanelDirect::ClipShow),
        (" JtBsS ", PanelDirect::SearchClipboard),
    ] {
        open_tools(panel, tool, window, cx);
        panel.navigation_key(Navigation::Down, window, cx);
        panel
            .search
            .update(cx, |input, cx| input.set_text(query, cx));
        panel.navigation_key(Navigation::Enter, window, cx);
        assert_tool(rx.try_recv().unwrap(), tool);
        assert!(rx.try_recv().is_err());
    }

    // 输入短别名后还能主动选择相关工具，松开此前按下的卡片不能抢先运行。
    open_tools(panel, PanelDirect::Clipboard, window, cx);
    panel.press_tool(PanelDirect::FileMenu, 7);
    filter_tools(panel, "jtb", cx);
    let results = panel.tool_results();
    assert_eq!(results[0], PanelDirect::Clipboard);
    assert!(results.contains(&PanelDirect::ClipboardMenu));
    assert!(panel.take_tool(PanelDirect::FileMenu, 7).is_none());
    panel.navigation_key(Navigation::Right, window, cx);
    panel.navigation_key(Navigation::Enter, window, cx);
    assert_tool(rx.try_recv().unwrap(), results[1]);
    assert!(rx.try_recv().is_err());
}

fn check_tool_refresh(
    panel: &mut TriggerPanel,
    rx: &Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    let search = Tool(PanelTool::SearchToggle);
    open_tools(panel, search, window, cx);
    panel.press_tool(search, 7);
    assert!(panel.take_tool(Tool(PanelTool::Bookmarks), 7).is_none());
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
        (8, Tool(PanelTool::SavePageLink)),
        (9, Tool(PanelTool::SaveSelectedFiles)),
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
            Tool(PanelTool::SavePageLink) => buttons.connector = false,
            Tool(PanelTool::SaveSelectedFiles) => buttons.review_busy = true,
            _ => buttons.busy = true,
        }
        panel.update_items(panel.items.clone(), context, None, cx);
        assert!(panel.take_tool(tool, 7).is_none());
        assert!(panel.tool_selection.is_none());
        panel.navigation_key(Navigation::Digit(digit), window, cx);
        drop(panel.body(cx));
        // 普通命令与收藏核对独立繁忙，不误锁另一组。
        if tool != Tool(PanelTool::SavePageLink) {
            let other = if tool == search {
                Tool(PanelTool::SaveSelectedFiles)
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

fn check_extra_tools_refresh(
    panel: &mut TriggerPanel,
    rx: &Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    for &tool in &TOOLS[9..] {
        open_tools(panel, tool, window, cx);
        filter_tools(panel, tool.alias(), cx);
        panel.press_tool(tool, 7);
        assert_eq!(panel.tool_press, Some((tool, 7)));
        let mut busy = context_for(tool);
        let buttons = busy.direct.as_mut().unwrap();
        buttons.connector = false;
        if matches!(
            tool,
            Tool(PanelTool::SaveSelectedLink | PanelTool::SaveTypedLink)
        ) {
            buttons.review_busy = true;
        } else {
            buttons.busy = true;
        }
        panel.update_items(panel.items.clone(), busy, None, cx);
        assert!(panel.tool_selection.is_none() && panel.tool_press.is_none());
        filter_tools(panel, tool.label(), cx);
        assert!(panel.tool_issue(tool).is_some());
        assert_eq!(panel.tool_results()[0], tool);
        assert!(!panel.visible_items.is_empty());
        drop(panel.body(cx));
        drop(panel.footer(true));
        panel.navigation_key(Navigation::Enter, window, cx);
        panel.navigation_key(Navigation::Digit(1), window, cx);
        panel.press_tool(tool, 7);
        assert!(panel.tool_press.is_none());
        let mut ready = context_for(tool);
        ready.direct.as_mut().unwrap().connector = false;
        panel.update_items(panel.items.clone(), ready, None, cx);
        assert!(panel.tool_issue(tool).is_none());
        assert!(panel.take_tool(tool, 7).is_none());
        panel.navigation_key(Navigation::Enter, window, cx);
        assert!(panel.tools_open && panel.is_visible() && rx.try_recv().is_err());

        // 切换呼出代次后即使仍是同名可用工具，也不能沿用按下状态和选择。
        panel.navigation_key(Navigation::Down, window, cx);
        panel.press_tool(tool, 7);
        assert_eq!(panel.tool_press, Some((tool, 7)));
        let mut next = context_for(tool);
        next.generation = 8;
        next.direct.as_mut().unwrap().generation = 8;
        panel.update_items(panel.items.clone(), next, None, cx);
        assert!(panel.take_tool(tool, 7).is_none());
        panel.navigation_key(Navigation::Enter, window, cx);
        assert!(panel.is_visible() && rx.try_recv().is_err());
    }
}

// 隐藏窗口首次绘制可能仍采用系统默认尺寸。约束面板本身，以日常显示大小验收。
struct PanelFrame(Entity<TriggerPanel>);

impl Render for PanelFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (width, height) = panel_size(TOOLS.len());
        div().w(px(width)).h(px(height)).child(self.0.clone())
    }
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
            // 各个工具都有同名且可执行的普通旧卡，能发现失效时误提交旧卡的情况。
            let cards = TOOLS
                .into_iter()
                .enumerate()
                .map(|(i, tool)| {
                    let mut card = super::direct_search::legacy_card(i as u64 + 1, tool);
                    card.title = format!("{} {} 仅旧卡", tool.label(), tool.alias());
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
                    let panel = cx.new(|cx| {
                        TriggerPanel::new(
                            cards,
                            direct_context(),
                            requests,
                            UiWake::new(),
                            window,
                            cx,
                        )
                    });
                    cx.new(|_| PanelFrame(panel))
                })
                .unwrap();
            // 按实际面板尺寸排版，核对三列六行都可见，末行不能被底栏遮住。
            let scroll = handle
                .update(cx, |frame, window, cx| {
                    frame.0.update(cx, |panel, cx| {
                        open_tools(panel, PanelDirect::FileMenu, window, cx);
                        panel.scroll.clone()
                    })
                })
                .unwrap();
            gpui::AnyWindowHandle::from(handle)
                .update(cx, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear();
                })
                .unwrap();
            assert_eq!(scroll.children_count(), TOOLS.len());
            let view = scroll.bounds();
            let (width, height) = panel_size(TOOLS.len());
            assert!(
                (px(width - 4.)..=px(width)).contains(&view.size.width),
                "{view:?}"
            );
            assert!(
                view.top() >= px(HEADER_HEIGHT + APPLICATION_HEIGHT)
                    && view.bottom() <= px(height - FOOTER_HEIGHT),
                "{view:?}"
            );
            for i in 0..TOOLS.len() {
                let tile = scroll.bounds_for_item(i).unwrap();
                assert!(
                    tile.size.width >= px(158.) && (px(60.)..=px(64.)).contains(&tile.size.height),
                    "{tile:?}"
                );
                assert!(
                    tile.left() >= view.left() && tile.right() <= view.right(),
                    "{tile:?}"
                );
                assert!(
                    tile.top() >= view.top() && tile.bottom() <= view.bottom(),
                    "{tile:?}"
                );
                if i >= COLUMNS {
                    assert!(tile.top() > scroll.bounds_for_item(i - COLUMNS).unwrap().bottom());
                }
                if i % COLUMNS != 0 {
                    assert!(tile.left() > scroll.bounds_for_item(i - 1).unwrap().right());
                }
            }
            handle
                .update(cx, |frame, window, cx| {
                    frame.0.update(cx, |panel, cx| {
                        check_tool_keys(panel, &rx, window, cx);
                        check_switch_with_pending_input(panel, &rx, window, cx);
                        check_exact_tools(panel, &rx, window, cx);
                        check_tool_refresh(panel, &rx, window, cx);
                        check_extra_tools_refresh(panel, &rx, window, cx);
                    })
                })
                .unwrap();
            done.send(()).unwrap();
            cx.quit();
        });
    verified.recv().unwrap();
}
