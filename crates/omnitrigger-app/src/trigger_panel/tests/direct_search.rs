use super::*;
use crate::{
    eaclip::Verb, execution::CommandAction, external_action::ExternalAction,
    plugins::PluginActionRef, settings::ActionSpec,
};

pub(super) fn legacy_card(id: u64, action: PanelDirect) -> PanelItem {
    let mut tile = item(id, action.label(), "", PanelState::Ready);
    tile.binding.action = match action {
        PanelDirect::FileMenu => ActionSpec::External(ExternalAction {
            provider: "Quicker".into(),
            command: CommandAction {
                program: if cfg!(windows) {
                    r"C:\Synthetic\QuickerStarter.exe"
                } else {
                    "/synthetic/QuickerStarter.exe"
                }
                .into(),
                args: vec!["PRIVATE".into()],
                working_directory: None,
            },
            disabled_reason: None,
        }),
        PanelDirect::Clipboard | PanelDirect::ClipShow => {
            ActionSpec::Invoke(omnitrigger_actions::ActionCall {
                package_id: "examples.n10-rust".into(),
                action_id: "toggle".into(),
                action_version: 1,
                input: serde_json::json!({"dataRoot":"PRIVATE"}),
            })
        }
    };
    tile.detail = crate::action_detail(&tile.binding.action);
    tile
}

#[test]
fn source_labels_distinguish_same_named_bindings_without_exposing_arguments() {
    let context = direct_context();
    let mut menu = legacy_card(41, PanelDirect::FileMenu);
    let direct = context.exact("wjcd");
    assert_eq!(menu.source_label(direct), Some("Quicker"));
    assert_eq!(menu.source_hint("Quicker"), "点击运行 Quicker");
    assert_eq!(menu.source_label(context.exact("文件")), Some("Quicker"));
    assert_eq!(
        menu.source_label(context.exact("文件菜单")),
        Some("Quicker")
    );
    let ActionSpec::External(external) = &mut menu.binding.action else {
        panic!()
    };
    external.command.program = "other.exe".into();
    assert!(menu.legacy_direct().is_none() && menu.source_label(None).is_none());
    assert_eq!(menu.source_label(direct), Some("外部动作"));
    assert!(!menu.source_hint("外部动作").contains("Quicker"));
    menu.binding.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
    assert!(menu.source_label(direct).is_none());

    let mut clips = legacy_card(42, PanelDirect::Clipboard);
    let direct = context.exact("剪贴板历史");
    assert_eq!(clips.source_label(direct), Some("旧动作包"));
    assert_eq!(
        clips.source_hint("旧动作包"),
        "点击运行 旧动作包 · examples.n10-rust"
    );
    let ActionSpec::Invoke(call) = &mut clips.binding.action else {
        panic!()
    };
    call.package_id = "other".into();
    clips.state = PanelState::Unavailable;
    assert_eq!(clips.source_label(direct), Some("动作包"));
    assert_eq!(clips.source_hint("动作包"), "未就绪 动作包 · other");

    let old_show = legacy_card(43, PanelDirect::ClipShow);
    assert_eq!(old_show.title, "打开剪贴板历史");
    assert_eq!(
        old_show.source_label(context.exact("dkjtb")),
        Some("旧动作包")
    );
}

#[test]
fn daily_aliases_select_the_header_independently_of_card_filters() {
    for (term, expected) in [
        ("文件菜单", PanelDirect::FileMenu),
        ("  WjcD ", PanelDirect::FileMenu),
        ("剪贴板", PanelDirect::Clipboard),
        ("剪贴板历史", PanelDirect::Clipboard),
        ("切换剪贴板历史", PanelDirect::Clipboard),
        ("JTB", PanelDirect::Clipboard),
        ("打开剪贴板", PanelDirect::ClipShow),
        ("打开剪贴板历史", PanelDirect::ClipShow),
        ("  DKjtB ", PanelDirect::ClipShow),
    ] {
        let mut context = direct_context();
        assert_eq!(context.exact(term), Some(expected));
        let Some(PanelRequest::Direct(action, target, 7)) = context.direct_request(expected) else {
            panic!("必须走直连入口");
        };
        assert_eq!(action, expected);
        assert_eq!(target.foreground, context.target.foreground);
        assert_eq!(target.pointer, context.target.pointer);
        context.generation += 1;
        assert!(context.direct_request(expected).is_none());
        context.direct_queries = false;
        assert!(context.exact(term).is_none());
    }
    for other in [
        "",
        "剪贴",
        "文件菜单设置",
        "动作 wjcd",
        "jtb1",
        "dkjtb1",
        "打开历史",
    ] {
        assert!(direct_context().exact(other).is_none());
    }
}

fn check_group_switches(
    panel: &mut TriggerPanel,
    rx: &std::sync::mpsc::Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    for group in [Group::Scoped, Group::Global] {
        for (term, action) in [
            ("文件菜单", PanelDirect::FileMenu),
            ("剪贴板", PanelDirect::Clipboard),
            ("打开剪贴板历史", PanelDirect::ClipShow),
        ] {
            let mut scene = legacy_card(44, action);
            scene.scope = Some("browser".into());
            let global = legacy_card(45, action);
            let cards = vec![scene, global];
            let index = usize::from(group == Group::Global);
            panel.present(window, cx);
            panel.update_items(cards.clone(), direct_context(), None, cx);
            type_query(panel, term, cx);
            press(panel, "down", false, window, cx);
            assert!(panel.selected.is_some());
            panel.set_group(group, cx);
            assert_eq!(panel.visible_items, [index]);
            assert_eq!(panel.chosen_direct(), Some(action));
            let badge = cards[index].source_label(panel.exact_direct());
            assert_eq!(
                badge,
                Some(if action == PanelDirect::FileMenu {
                    "Quicker"
                } else {
                    "旧动作包"
                })
            );
            panel.hovered = Some(cards[index].id);
            drop(panel.body(cx));
            drop(panel.footer(true));
            let mut missing = direct_context();
            missing.direct = None;
            panel.update_items(cards.clone(), missing, None, cx);
            press(panel, "enter", false, window, cx);
            assert!(panel.is_visible() && rx.try_recv().is_err());
            panel.update_items(cards.clone(), direct_context(), None, cx);
            panel.navigation_key(omnitrigger_windows::PanelKey::Enter, window, cx);
            assert!(
                matches!(rx.try_recv(), Ok(PanelRequest::Direct(sent, _, 7)) if sent == action)
            );
            // 先切分组再输入，方向键与数字键都能明确选择组内那张卡。
            for key in ["enter", "1"] {
                panel.present(window, cx);
                panel.set_group(group, cx);
                type_query(panel, term, cx);
                assert_eq!(panel.chosen_direct(), Some(action));
                if key == "enter" {
                    press(panel, "down", false, window, cx);
                }
                press(panel, key, false, window, cx);
                assert!(
                    matches!(rx.try_recv(), Ok(PanelRequest::Run(b, _, 7)) if *b == cards[index].binding)
                );
                assert!(rx.try_recv().is_err());
            }
        }
    }
}

fn old_pair(title: &str) -> Vec<PanelItem> {
    let mut old = legacy_card(71, PanelDirect::FileMenu);
    old.title = title.into();
    old.binding.message = title.into();
    vec![old, item(72, title, "备用", PanelState::Ready)]
}

#[test]
fn old_file_and_clipboard_cards_are_never_implicit_targets_or_skipped_over() {
    for title in [
        "文件菜单",
        "剪贴板",
        "打开剪贴板历史",
        "打开剪贴板",
        "剪贴板历史",
        "切换剪贴板历史",
        " JtB ",
        "WJCD",
        "dkjtb",
    ] {
        let mut cards = old_pair(title);
        assert!(cards[0].legacy_direct().is_some());
        assert_eq!(first_ready(&cards, &[0, 1]), Some(0));
        assert_eq!(automatic_choice(&cards, &[0, 1]), None);
        assert_eq!(enter_target(&cards, &[0, 1], None, title), None);
        assert_eq!(enter_target(&cards, &[0, 1], Some(0), title), Some(71));
        assert_eq!(enter_target(&cards, &[1, 0], None, title), Some(72));
        assert_eq!(ready_at(&cards, &[0, 1], 0), Some(71));
        cards[1].state = PanelState::Running;
        assert_eq!(enter_target(&cards, &[1, 0], None, title), None);
    }
    // 其他旧绑定与仅同名的普通卡不受影响。
    assert_eq!(
        enter_target(&old_pair("其他操作"), &[0, 1], None, "其他"),
        Some(71)
    );
    assert_eq!(
        enter_target(&old_pair("文件菜单"), &[1], None, "文件"),
        Some(72)
    );
}

#[test]
fn program_card_requires_the_absolute_starter_and_one_canonical_action_argument() {
    let mut cards = old_pair("剪贴板");
    let ActionSpec::External(old) = &cards[0].binding.action else {
        panic!()
    };
    let mut cmd = old.command.clone();
    let arg = "quicker:runaction:00000000-0000-0000-0000-000000000001";
    cmd.args = vec![arg.into()];
    cards[0].binding.action = ActionSpec::Command(cmd.clone());
    assert_eq!(cards[0].source_label(None), Some("Quicker"));
    assert_eq!(enter_target(&cards, &[0, 1], None, "剪贴"), None);
    assert_eq!(enter_target(&cards, &[0, 1], Some(0), "剪贴"), Some(71));
    // 只识别来源，不纳入批量更换，也不虚构外部动作的执行回执。
    assert!(crate::legacy_wheel::legacy_id(&cards[0].binding.action).is_none());
    let route = crate::hit_route::Route::for_action(&cards[0].binding.action, false);
    assert_eq!(route.label(), Some("Quicker"));
    assert!(route.status().is_none());
    for (program, args) in [
        ("QuickerStarter.exe", vec![arg]),
        ("other.exe", vec![arg]),
        (cmd.program.as_str(), vec![]),
        (
            &cmd.program,
            vec!["quicker:runaction:00000000-0000-0000-0000-000000000000"],
        ),
        (&cmd.program, vec!["quicker:runaction:invalid"]),
        (&cmd.program, vec![arg, "extra"]),
    ] {
        cards[0].binding.action = ActionSpec::Command(CommandAction {
            program: program.into(),
            args: args.into_iter().map(String::from).collect(),
            working_directory: None,
        });
        assert_eq!(cards[0].source_label(None), None);
        assert_eq!(enter_target(&cards, &[0, 1], None, "剪贴"), Some(71));
    }
}

fn check_legacy_choices(
    panel: &mut TriggerPanel,
    rx: &std::sync::mpsc::Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
) {
    for (title, partial, expected) in [
        ("文件菜单", "文件菜", PanelDirect::FileMenu),
        ("剪贴板", "剪贴", PanelDirect::Clipboard),
        ("打开剪贴板历史", "打开剪", PanelDirect::ClipShow),
    ] {
        let cards = old_pair(title);
        for daily in [true, false] {
            let mut context = direct_context();
            if !daily {
                context.direct_queries = false;
                context.direct = None;
            }
            let term = if daily { partial } else { title };
            panel.present(window, cx);
            panel.update_items(cards.clone(), context.clone(), None, cx);
            // 搜索观察通知还在队列时直接回车，不启动旧入口或第二张卡。
            panel
                .search
                .update(cx, |input, cx| input.set_text(term, cx));
            press(panel, "enter", false, window, cx);
            assert!(panel.is_visible() && rx.try_recv().is_err());
            assert_eq!(panel.manual_choice(), Some(expected));
            assert!(panel.selected.is_none());
            drop(panel.footer(true));
            panel.set_group(Group::Global, cx);
            panel.hovered = Some(71);
            press(panel, "enter", false, window, cx);
            assert!(panel.is_visible() && rx.try_recv().is_err());
            panel.update_items(vec![cards[1].clone()], context.clone(), None, cx);
            press(panel, "enter", false, window, cx);
            assert!(panel.selection_lost && rx.try_recv().is_err());
            press(panel, "down", false, window, cx);
            press(panel, "enter", false, window, cx);
            assert!(matches!(rx.try_recv(),Ok(PanelRequest::Run(b,_,7)) if *b==cards[1].binding));
            for key in ["enter", "1"] {
                panel.present(window, cx);
                panel.update_items(cards.clone(), context.clone(), None, cx);
                type_query(panel, term, cx);
                if key == "enter" {
                    press(panel, "down", false, window, cx);
                }
                press(panel, key, false, window, cx);
                assert!(
                    matches!(rx.try_recv(),Ok(PanelRequest::Run(b,_,7)) if *b==cards[0].binding)
                );
                assert!(rx.try_recv().is_err());
            }
            if daily {
                panel.present(window, cx);
                type_query(panel, partial, cx);
                assert_eq!(panel.manual_choice(), Some(expected));
                type_query(panel, title, cx);
                assert!(panel.manual_choice().is_none());
                press(panel, "enter", false, window, cx);
                assert!(
                    matches!(rx.try_recv(),Ok(PanelRequest::Direct(action,_,7)) if action==expected)
                );
            }
        }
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
            legacy_card(41, PanelDirect::FileMenu),
            legacy_card(42, PanelDirect::Clipboard),
            legacy_card(43, PanelDirect::ClipShow),
        ];
        let handle = cx.open_window(WindowOptions { show: false, focus: false, ..Default::default() }, |window, cx| {
            cx.new(|cx| TriggerPanel::new(items.clone(), direct_context(), requests, UiWake::new(), window, cx))
        }).unwrap();
        handle.update(cx, |panel, window, cx| {
            check_legacy_choices(panel, &rx, window, cx);
            check_group_switches(panel, &rx, window, cx);
            panel.update_items(items.clone(), direct_context(), None, cx);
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
            for (term, verb) in [
                ("文件菜单", PanelDirect::FileMenu),
                (" JTB ", PanelDirect::Clipboard),
                ("剪贴板", PanelDirect::Clipboard),
                ("打开剪贴板", PanelDirect::ClipShow),
                ("打开剪贴板历史", PanelDirect::ClipShow),
                ("dkjtb", PanelDirect::ClipShow),
            ] {
                panel.present(window, cx);
                assert_eq!(panel.clipboard_button(), PanelDirect::Clipboard);
                type_query(panel, term, cx);
                if verb == PanelDirect::ClipShow {
                    assert_eq!(panel.clipboard_button().button(), ("panel-clip-show", "打开历史"));
                } else {
                    assert_eq!(panel.clipboard_button().button(), ("panel-clipboard", "剪贴板"));
                }
                // 悬停旧卡只提示点击来源，不能把默认回车从直连切到旧绑定。
                panel.hovered = panel.visible_items.first().map(|&i| panel.items[i].id);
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
            // 同一位置从切换变为打开时，不沿用按下旧按钮的动作。
            panel.present(window,cx);
            panel.direct_press = Some((PanelDirect::Clipboard, 7));
            panel.search.update(cx, |input, cx| input.set_text("打开剪贴板历史", cx));
            assert!(panel.release_direct(PanelDirect::Clipboard, 7, cx).is_none());
            panel.set_query("打开剪贴板历史".into());
            assert!(panel.direct_press.is_none());
            assert_eq!(panel.visible_items, vec![2]);
            press(panel,"1",false,window,cx);
            assert!(matches!(rx.try_recv(), Ok(PanelRequest::Run(binding, _, 7)) if *binding == items[2].binding));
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
