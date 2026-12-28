use super::*;

#[test]
fn daily_aliases_require_the_all_group_and_never_generate_a_binding_request() {
    for (term, expected) in [
        ("文件菜单", PanelDirect::FileMenu),
        ("  WjcD ", PanelDirect::FileMenu),
        ("剪贴板", PanelDirect::Clipboard),
        ("剪贴板历史", PanelDirect::Clipboard),
        ("切换剪贴板历史", PanelDirect::Clipboard),
        ("JTB", PanelDirect::Clipboard),
    ] {
        let mut context = direct_context();
        assert_eq!(context.exact(Group::All, term), Some(expected));
        assert_eq!(context.exact(Group::Scoped, term), None);
        assert_eq!(context.exact(Group::Global, term), None);
        let Some(PanelRequest::Direct(action, target, 7)) = context.direct_request(expected) else {
            panic!("必须走直连入口");
        };
        assert_eq!(action, expected);
        assert_eq!(target.foreground, context.target.foreground);
        assert_eq!(target.pointer, context.target.pointer);
        context.generation += 1;
        assert!(context.direct_request(expected).is_none());
        context.direct_queries = false;
        assert!(context.exact(Group::All, term).is_none());
    }
    for other in ["", "剪贴", "文件菜单设置", "动作 wjcd", "jtb1"] {
        assert!(direct_context().exact(Group::All, other).is_none());
    }
}

fn type_query(panel: &mut TriggerPanel, query: &str, cx: &mut Context<TriggerPanel>) {
    panel
        .search
        .update(cx, |input, cx| input.set_text(query.to_owned(), cx));
    panel.set_query(query.to_owned());
}

fn press(
    panel: &mut TriggerPanel,
    key: &str,
    held: bool,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    panel.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: held,
        },
        window,
        cx,
    );
}

#[test]
#[ignore = "独立隐藏面板，只检查发往测试通道的请求，不连接宿主或模拟输入"]
fn isolated_direct_search() {
    use gpui::{Application, EntityInputHandler, WindowOptions};
    let (done, verified) = std::sync::mpsc::channel();
    Application::new().with_assets(crate::Assets).run(move |cx| {
        crate::message_input::init(cx);
        let (requests, rx) = std::sync::mpsc::sync_channel(8);
        let items = vec![
            item(41, "文件菜单", "旧动作", PanelState::Ready),
            item(42, "剪贴板", "旧动作", PanelState::Ready),
        ];
        let handle = cx.open_window(WindowOptions { show: false, focus: false, ..Default::default() }, |window, cx| {
            cx.new(|cx| TriggerPanel::new(items.clone(), direct_context(), requests, UiWake::new(), window, cx))
        }).unwrap();
        handle.update(cx, |panel, window, cx| {
            panel.present(window, cx);
            panel.search.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(None, "jtb", None, window, cx);
            });
            panel.set_query("jtb".into());
            assert!(panel.search.read(cx).is_composing());
            press(panel, "enter", false, window, cx);
            press(panel, "1", false, window, cx);
            assert!(rx.try_recv().is_err() && panel.is_visible());
            panel.search.update(cx, |input, cx| input.unmark_text(window, cx));
            press(panel, "escape", false, window, cx);
            assert!(panel.search.read(cx).text_ref().is_empty());
            assert!(rx.try_recv().is_err() && panel.is_visible());
            for (term, verb) in [("文件菜单", PanelDirect::FileMenu), (" JTB ", PanelDirect::Clipboard), ("剪贴板", PanelDirect::Clipboard)] {
                panel.present(window, cx);
                type_query(panel, term, cx);
                assert_eq!(panel.chosen_direct(), Some(verb));
                assert_eq!(panel.selected, None);
                drop(panel.body(cx));
                drop(panel.footer(true));
                for state in [None, Some(DirectButtons { generation:7, busy:true }), Some(DirectButtons { generation:6, busy:false })] {
                    let mut context = direct_context();
                    context.direct = state;
                    panel.update_items(items.clone(), context, None, cx);
                    press(panel,"enter",false,window,cx);
                    assert!(panel.is_visible() && rx.try_recv().is_err());
                }
                panel.update_items(items.clone(), direct_context(), None, cx);
                press(panel,"enter",true,window,cx);
                assert!(panel.is_visible() && rx.try_recv().is_err());
                press(panel,"enter",false,window,cx);
                press(panel,"enter",false,window,cx);
                assert!(!panel.is_visible());
                assert!(matches!(rx.try_recv(),Ok(PanelRequest::Direct(sent, target, 7))
                    if sent == verb && target.foreground == direct_context().target.foreground));
                assert!(rx.try_recv().is_err());
            }
            // 明确选卡片可以执行同名绑定。上移可切回页眉，直连不占数字编号。
            for key in ["enter", "1"] {
                panel.present(window,cx);
                type_query(panel,"剪贴板",cx);
                if key == "enter" {
                    for nav in ["down","up","down"] {
                        press(panel,nav,false,window,cx);
                        assert_eq!(panel.chosen_direct().is_some(), nav == "up");
                    }
                }
                press(panel,key,false,window,cx);
                assert!(matches!(rx.try_recv(), Ok(PanelRequest::Run(binding, _, 7)) if *binding == items[1].binding));
            }
            panel.present(window,cx);
            type_query(panel,"文件菜单",cx);
            press(panel,"down",false,window,cx);
            panel.press_tile(41,7);
            let mut changed = items.clone();
            changed[0].binding.message = "同编号已改动".into();
            panel.update_items(changed, direct_context(), None, cx);
            assert!(panel.take_tile(41,7).is_none());
            press(panel,"enter",false,window,cx);
            assert!(panel.is_visible() && rx.try_recv().is_err());
            panel.update_items(items.clone(), direct_context(), None, cx);
            panel.press_tile(41,7);
            assert!(panel.take_tile(41,8).is_none());
            panel.press_tile(41,7);
            assert!(matches!(panel.take_tile(41,7),Some(PanelRequest::Run(binding,_,7)) if *binding == items[0].binding));
            assert!(panel.take_tile(41,7).is_none());
            // 搜索框观察通知未送达，回车也要按最新文字处理。
            panel.search.update(cx, |input, cx| input.set_text("wjcd", cx));
            press(panel,"enter",false,window,cx);
            assert!(matches!(rx.try_recv(), Ok(PanelRequest::Direct(PanelDirect::FileMenu,_,7))));
            assert!(rx.try_recv().is_err());
            panel.present(window, cx);
            panel.update_items(vec![], direct_context(), None, cx);
            type_query(panel, "wjcd", cx);
            assert!(panel.visible_items.is_empty());
            press(panel, "enter", false, window, cx);
            assert!(matches!(rx.try_recv(), Ok(PanelRequest::Direct(PanelDirect::FileMenu,_,7))));
            panel.present(window, cx);
            let mut test = direct_context();
            test.direct_queries = false;
            test.direct = None;
            panel.update_items(items.clone(), test, None, cx);
            type_query(panel, "剪贴板", cx);
            press(panel, "enter", false, window, cx);
            assert!(matches!(rx.try_recv(),Ok(PanelRequest::Run(binding, _, 7)) if *binding == items[1].binding));
            assert!(rx.try_recv().is_err());
        }).unwrap();
        done.send(()).unwrap();
        cx.quit();
    });
    verified.recv().unwrap();
}
