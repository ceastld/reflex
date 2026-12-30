use super::*;
use crate::{
    eaclip::Verb, execution::CommandAction, external_action::ExternalAction,
    plugins::PluginActionRef, settings::ActionSpec,
};

pub(super) fn legacy_card(id: u64, action: PanelDirect) -> PanelItem {
    let mut tile = item(id, action.label(), "", PanelState::Ready);
    tile.binding.action = match action {
        PanelDirect::FileMenu
        | PanelDirect::WindowMenu
        | PanelDirect::ClipboardMenu
        | PanelDirect::TextMenu
        | PanelDirect::SearchClipboard
        | PanelDirect::Tool(_) => ActionSpec::External(ExternalAction {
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
    assert!(menu.legacy_alias().is_none() && menu.source_label(None).is_none());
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
        ("打开文件菜单", PanelDirect::FileMenu),
        (" WenJianCaiDan ", PanelDirect::FileMenu),
        ("  WjcD ", PanelDirect::FileMenu),
        ("窗口菜单", PanelDirect::WindowMenu),
        ("  CkCd ", PanelDirect::WindowMenu),
        ("文本菜单", PanelDirect::TextMenu),
        ("  WbCd ", PanelDirect::TextMenu),
        ("剪贴板菜单", PanelDirect::ClipboardMenu),
        ("  JtBcD ", PanelDirect::ClipboardMenu),
        ("搜索剪贴板", PanelDirect::SearchClipboard),
        ("剪贴板搜索", PanelDirect::SearchClipboard),
        ("搜索剪贴板历史", PanelDirect::SearchClipboard),
        ("  SsJtB ", PanelDirect::SearchClipboard),
        (" JtBsS ", PanelDirect::SearchClipboard),
        ("剪贴板", PanelDirect::Clipboard),
        ("独立剪贴板", PanelDirect::Clipboard),
        (" JianTieBan ", PanelDirect::Clipboard),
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
        "文件菜",
        "打开文件菜单设置",
        "独立剪贴板设置",
        "wenjiancaidanx",
        "jiantieban 1",
        "文件菜单设置",
        "动作 wjcd",
        "jtb1",
        "dkjtb1",
        "jtbcd1",
        "wbcd1",
        "ssjtb 设置",
        "jtbss1",
        "文本菜单设置",
        "剪贴板搜",
        "搜索剪贴板设置",
        "ckcd 设置",
        "剪贴板菜",
        "窗口菜单设置",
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
            ("窗口菜单", PanelDirect::WindowMenu),
            ("文本菜单", PanelDirect::TextMenu),
            ("剪贴板菜单", PanelDirect::ClipboardMenu),
            ("搜索剪贴板", PanelDirect::SearchClipboard),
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
                Some(
                    if matches!(action, PanelDirect::Clipboard | PanelDirect::ClipShow) {
                        "旧动作包"
                    } else {
                        "Quicker"
                    }
                )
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

fn scoped_pair() -> Vec<PanelItem> {
    let mut direct = item(70, "剪贴板", "EaClip", PanelState::Unavailable);
    direct.kind = PanelKind::Plugin;
    direct.scope = Some("浏览器".into());
    direct.binding.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
    direct.binding.spec.pointer_scope.allow = vec!["chrome.exe".into()];
    let mut cards = old_pair("剪贴板（旧）");
    cards[1].binding.spec.activation =
        omnitrigger_core::Activation::Press(omnitrigger_core::Button::Key(0x58));
    cards.insert(0, direct);
    cards
}

#[test]
fn enabled_scoped_action_blocks_only_the_matching_implicit_quicker_fallback() {
    let mut cards = scoped_pair();
    assert_eq!(cards[1].source_label(None), Some("Quicker"));
    assert!(cards[2].source_label(None).is_none());
    for (group, query) in [
        (Group::All, "剪贴"),
        (Group::All, "旧"),
        (Group::Global, "剪贴"),
    ] {
        let visible = filter_items(&cards, group, query);
        let old = visible.iter().position(|&index| index == 1).unwrap();
        assert_eq!(first_ready(&cards, &visible), Some(old));
        assert_eq!(automatic_choice(&cards, &visible, ""), None);
        assert_eq!(enter_target(&cards, &visible, None, query), None);
        assert_eq!(enter_target(&cards, &visible, Some(old), query), Some(71));
        assert_eq!(ready_at(&cards, &visible, old), Some(71));
    }
    // 不匹配呼出目标时，专属项不会进入原始列表。同名普通动作也不受影响。
    assert_eq!(automatic_choice(&cards[1..], &[0, 1], ""), Some(0));
    assert_eq!(automatic_choice(&cards, &[2, 1], ""), Some(0));
    for state in [PanelState::Running, PanelState::Ready] {
        cards[0].state = state;
        assert_eq!(automatic_choice(&cards, &[1], ""), None);
        assert_eq!(enter_target(&cards, &[1], None, "旧"), None);
    }
    assert_eq!(automatic_choice(&cards, &[0, 1], ""), Some(0));
    cards[0].state = PanelState::Disabled;
    cards[0].binding.enabled = false;
    assert_eq!(automatic_choice(&cards, &[1], ""), Some(0));
    cards[0].state = PanelState::Unavailable;
    cards[0].binding.enabled = true;
    cards[0].binding.spec.activation = cards[2].binding.spec.activation;
    assert_eq!(automatic_choice(&cards, &[1], ""), Some(0));
}

#[test]
fn matching_gesture_uses_the_same_scoped_guard_for_a_renamed_card() {
    use omnitrigger_core::{Activation, Button, GestureDirection, GestureShape, MouseButton};
    let mut cards = scoped_pair();
    cards[0].binding.spec.pointer_scope = Default::default();
    cards[0].binding.spec.process_scope.allow = vec!["chrome.exe".into()];
    for card in &mut cards[..2] {
        card.binding.spec.held.clear();
        card.binding.spec.activation = Activation::Gesture {
            button: Button::Mouse(MouseButton::Right),
            shape: GestureShape::from_directions(&[
                GestureDirection::Down,
                GestureDirection::Right,
            ])
            .unwrap(),
        };
    }
    assert_eq!(enter_target(&cards, &[1], None, "旧"), None);
    assert_eq!(enter_target(&cards, &[1], Some(0), "旧"), Some(71));
}

#[test]
fn old_file_and_clipboard_cards_are_never_implicit_targets_or_skipped_over() {
    for title in [
        "文件菜单",
        "打开文件菜单",
        " WenJianCaiDan ",
        "窗口菜单",
        "文本菜单",
        "剪贴板菜单",
        "搜索剪贴板",
        "剪贴板搜索",
        "搜索剪贴板历史",
        " WBcD ",
        "SSjtb",
        "jtbSS",
        " CkCd ",
        "JTBCD",
        "剪贴板",
        "独立剪贴板",
        " JianTieBan ",
        "打开剪贴板历史",
        "打开剪贴板",
        "剪贴板历史",
        "切换剪贴板历史",
        " JtB ",
        "WJCD",
        "dkjtb",
    ] {
        let mut cards = old_pair(title);
        assert!(cards[0].legacy_alias().is_some());
        assert_eq!(first_ready(&cards, &[0, 1]), Some(0));
        assert_eq!(automatic_choice(&cards, &[0, 1], ""), None);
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
fn quick_search_only_aliases_protect_old_cards_without_running_tools_or_copying() {
    let context = direct_context();
    for title in [
        "切换聚合搜索",
        " JhSs ",
        "收藏网页链接",
        "xzlj",
        "新建笔记",
        "sssc",
        "打开收藏",
        "书签菜单",
        "cklb",
        "只读文字收藏",
        "复制选区收藏",
        "FZSC",
        "收藏选中文件",
        "手动收藏网址",
    ] {
        let cards = old_pair(title);
        assert!(context.exact(title).is_none(), "{title}");
        assert!(cards[0].legacy_alias().is_some(), "{title}");
        assert_eq!(automatic_choice(&cards, &[0, 1], ""), None, "{title}");
        assert_eq!(enter_target(&cards, &[0, 1], None, title), None, "{title}");
        assert_eq!(enter_target(&cards, &[0, 1], Some(0), title), Some(71));
        assert_eq!(automatic_choice(&cards, &[1, 0], ""), Some(0));
    }
    for title in ["文件菜", "剪贴", "聚合", "收藏", "fzsc 1", "剪贴板设置"] {
        let cards = old_pair(title);
        assert!(cards[0].legacy_alias().is_none(), "{title}");
        assert_eq!(automatic_choice(&cards, &[0, 1], ""), Some(0));
    }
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

const PARAMETERIZED_ACTION: &str =
    "quicker:runaction:00000000-0000-0000-0000-000000000001?私有内容";

fn set_program_card(card: &mut PanelItem, args: &[&str]) {
    let ActionSpec::External(old) = &card.binding.action else {
        panic!()
    };
    let mut command = old.command.clone();
    command.args = args.iter().map(|arg| (*arg).to_owned()).collect();
    card.binding.action = ActionSpec::Command(command);
    card.detail = crate::action_detail(&card.binding.action);
}

#[test]
fn exact_tool_names_do_not_auto_run_unrecognized_starter_arguments() {
    for title in [
        "收藏选中网址",
        "xzlj",
        "新建笔记",
        "书签菜单",
        "打开剪贴板历史",
    ] {
        let mut cards = old_pair(title);
        set_program_card(&mut cards[0], &[PARAMETERIZED_ACTION, "extra"]);
        assert!(cards[0].legacy_alias().is_none());
        assert_eq!(enter_target(&cards, &[0, 1], None, title), None);
        assert_eq!(enter_target(&cards, &[0, 1], Some(0), title), Some(71));
        assert_eq!(enter_target(&cards, &[1, 0], None, title), Some(72));
        let ActionSpec::Command(command) = &mut cards[0].binding.action else {
            panic!()
        };
        command.program = "other.exe".into();
        assert_eq!(enter_target(&cards, &[0, 1], None, title), Some(71));
    }
}

#[test]
fn parameterized_starter_shows_only_the_source_and_requires_a_deliberate_choice() {
    let mut cards = old_pair("剪贴板");
    set_program_card(&mut cards[0], &[PARAMETERIZED_ACTION]);
    let old = &cards[0];
    assert_eq!(old.source_label(None), Some("Quicker"));
    assert_eq!(old.source_hint("Quicker"), "点击运行 Quicker");
    assert_eq!(old.legacy_alias(), Some(Verb::ClipToggle));
    assert!(crate::legacy_wheel::legacy_id(&old.binding.action).is_none());
    for hidden in ["quicker:runaction:", "000000000001", "私有内容"] {
        assert!(filter_items(&cards, Group::All, hidden).is_empty());
    }
    assert_eq!(enter_target(&cards, &[0, 1], None, "剪贴"), None);
    assert_eq!(enter_target(&cards, &[0, 1], Some(0), "剪贴"), Some(71));
}

#[test]
fn scoped_eaclip_blocks_implicit_starter_choices_even_for_unrecognized_arguments() {
    for args in [
        vec![PARAMETERIZED_ACTION],
        vec![PARAMETERIZED_ACTION, "extra"],
        vec!["quicker:runaction:invalid?私有内容"],
    ] {
        let mut cards = scoped_pair();
        set_program_card(&mut cards[1], &args);
        // 旧卡已经改名，切到全局组还会把同输入的 EaClip 专属卡隐藏。
        let visible = filter_items(&cards, Group::Global, "旧");
        assert_eq!(visible, [1, 2]);
        assert_eq!(automatic_choice(&cards, &visible, ""), None);
        assert_eq!(enter_target(&cards, &visible, None, "旧"), None);
        assert_eq!(enter_target(&cards, &visible, Some(0), "旧"), Some(71));
        assert_eq!(ready_at(&cards, &visible, 0), Some(71));
        // 没有匹配的专属绑定时，未确认的调用仍按原来的普通程序卡处理。
        if args.len() > 1 {
            assert_eq!(enter_target(&cards[1..], &[0, 1], None, "旧"), Some(71));
        }
        let ActionSpec::Command(command) = &mut cards[1].binding.action else {
            panic!()
        };
        command.program = "other.exe".into();
        assert_eq!(enter_target(&cards[1..], &[0, 1], None, "旧"), Some(71));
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
        ("打开文件菜单", "打开文件", PanelDirect::FileMenu),
        ("WenJianCaiDan", "wenjian", PanelDirect::FileMenu),
        ("窗口菜单", "窗口菜", PanelDirect::WindowMenu),
        ("文本菜单", "文本菜", PanelDirect::TextMenu),
        ("剪贴板菜单", "剪贴板菜", PanelDirect::ClipboardMenu),
        ("搜索剪贴板", "搜索剪贴", PanelDirect::SearchClipboard),
        ("剪贴板", "剪贴", PanelDirect::Clipboard),
        ("独立剪贴板", "独立剪", PanelDirect::Clipboard),
        ("JianTieBan", "jiantie", PanelDirect::Clipboard),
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
            assert_eq!(
                panel.manual_choice().and_then(PanelItem::legacy_alias),
                Some(expected.verb())
            );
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
                assert_eq!(
                    panel.manual_choice().and_then(PanelItem::legacy_alias),
                    Some(expected.verb())
                );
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

fn check_scoped_refresh(
    panel: &mut TriggerPanel,
    rx: &std::sync::mpsc::Receiver<PanelRequest>,
    window: &mut Window,
    cx: &mut Context<TriggerPanel>,
    parameterized: bool,
) {
    let mut cards = scoped_pair();
    // 用额外参数模拟不能认定具体用途的手填命令。只有同输入的专属项会挡住它。
    if parameterized {
        set_program_card(&mut cards[1], &[PARAMETERIZED_ACTION, "extra"]);
    }
    let mut disabled = cards.clone();
    disabled[0].state = PanelState::Disabled;
    disabled[0].binding.enabled = false;
    panel.present(window, cx);
    panel.update_items(disabled.clone(), direct_context(), None, cx);
    type_query(panel, "旧", cx);
    assert_eq!(panel.selected, Some(0));
    assert_eq!(
        panel.card_source(&panel.items[1], None),
        (!parameterized).then_some("Quicker")
    );
    // 专属动作启用，原来自动选中的全局旧卡不能继续接收回车。
    cards[0].state = PanelState::Ready;
    panel.update_items(cards.clone(), direct_context(), None, cx);
    assert!(panel.selected.is_none());
    press(panel, "enter", false, window, cx);
    panel.set_group(Group::Global, cx);
    for state in [
        PanelState::Ready,
        PanelState::Running,
        PanelState::Unavailable,
    ] {
        cards[0].state = state;
        panel.update_items(cards.clone(), direct_context(), None, cx);
        assert_eq!(panel.manual_choice().map(|card| card.id), Some(71));
        assert_eq!(panel.card_source(&panel.items[1], None), Some("Quicker"));
        drop(panel.footer(true));
        panel.navigation_key(omnitrigger_windows::PanelKey::Enter, window, cx);
        press(panel, "1", true, window, cx);
        assert!(panel.is_visible() && rx.try_recv().is_err());
    }
    // 仍在当前筛选时，停用专属动作不能让旧卡自动获得回车。明确选择可跨刷新保留。
    panel.update_items(disabled, direct_context(), None, cx);
    press(panel, "enter", false, window, cx);
    assert!(panel.selection_lost && rx.try_recv().is_err());
    press(panel, "down", false, window, cx);
    panel.update_items(cards.clone(), direct_context(), None, cx);
    press(panel, "enter", true, window, cx);
    assert!(panel.is_visible() && rx.try_recv().is_err());
    press(panel, "enter", false, window, cx);
    assert!(matches!(rx.try_recv(), Ok(PanelRequest::Run(b, _, 7)) if *b == cards[1].binding));

    panel.present(window, cx);
    type_query(panel, "剪贴", cx);
    panel.press_tile(71, 7);
    assert!(
        matches!(panel.take_tile(71, 7), Some(PanelRequest::Run(b, _, 7)) if *b == cards[1].binding)
    );
    press(panel, "2", false, window, cx);
    assert!(matches!(rx.try_recv(), Ok(PanelRequest::Run(b, _, 7)) if *b == cards[1].binding));
    panel.present(window, cx);
    panel.set_group(Group::Global, cx);
    type_query(panel, "剪贴板", cx);
    press(panel, "enter", false, window, cx);
    assert!(matches!(
        rx.try_recv(),
        Ok(PanelRequest::Direct(PanelDirect::Clipboard, _, 7))
    ));
    assert!(rx.try_recv().is_err());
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
    use PanelDirect::{
        ClipShow, Clipboard, ClipboardMenu, FileMenu, SearchClipboard, TextMenu, WindowMenu,
    };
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
            let mut old = old_pair("收藏选中网址");
            set_program_card(&mut old[0], &[PARAMETERIZED_ACTION, "extra"]);
            panel.update_items(old.clone(), direct_context(), None, cx);
            panel.present(window, cx);
            type_query(panel, "收藏选中网址", cx);
            assert!(panel.selected.is_none());
            assert_eq!(panel.card_source(panel.manual_choice().unwrap(), None), Some("Quicker"));
            drop(panel.footer(true));
            press(panel, "enter", false, window, cx);
            assert!(panel.is_visible() && rx.try_recv().is_err());
            panel.toggle_tools(cx);
            press(panel, "enter", false, window, cx);
            assert!(matches!(rx.try_recv(), Ok(PanelRequest::Direct(
                PanelDirect::Tool(PanelTool::SaveSelectedLink), _, 7
            ))));
            assert!(rx.try_recv().is_err());
            for parameterized in [false, true] {
                check_scoped_refresh(panel, &rx, window, cx, parameterized);
            }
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
                ("窗口菜单", WindowMenu),
                (" CkCd ", WindowMenu),
                ("文本菜单", TextMenu),
                (" WbCd ", TextMenu),
                ("剪贴板菜单", ClipboardMenu),
                (" JtBcD ", ClipboardMenu),
                ("搜索剪贴板", SearchClipboard),
                ("剪贴板搜索", SearchClipboard),
                ("搜索剪贴板历史", SearchClipboard),
                (" SsJtB ", SearchClipboard),
                (" JtBsS ", SearchClipboard),
                (" JTB ", PanelDirect::Clipboard),
                ("剪贴板", PanelDirect::Clipboard),
                ("打开剪贴板", PanelDirect::ClipShow),
                ("打开剪贴板历史", PanelDirect::ClipShow),
                ("dkjtb", PanelDirect::ClipShow),
            ] {
                panel.present(window, cx);
                assert_eq!(panel.header_actions(), [FileMenu, Clipboard]);
                type_query(panel, term, cx);
                let expected = match verb {
                    WindowMenu | TextMenu => [verb, Clipboard],
                    ClipboardMenu | ClipShow | SearchClipboard => [FileMenu, verb],
                    _ => [FileMenu, Clipboard],
                };
                assert_eq!(panel.header_actions(), expected);
                if verb == ClipShow {
                    assert_eq!(expected[1].button(), ("panel-clip-show", "打开历史"));
                }
                // 悬停旧卡只提示点击来源，不能把默认回车从直连切到旧绑定。
                panel.hovered = panel.visible_items.first().map(|&i| panel.items[i].id);
                assert_eq!(panel.chosen_direct(), Some(verb));
                assert_eq!(panel.selected, None);
                drop(panel.body(cx));
                drop(panel.footer(true));
                let ready = direct_context().direct.unwrap();
                for state in [None, Some(DirectButtons { busy:true, ..ready }), Some(DirectButtons { generation:6, ..ready })] {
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
            // 输入框观察通知尚未送达时，替换页眉动作不能提交前一个按钮。
            for (slot, previous, term, menu) in [
                (0, FileMenu, "ckcd", WindowMenu),
                (1, Clipboard, "jtbcd", ClipboardMenu),
                (0, FileMenu, "wbcd", TextMenu),
                (1, Clipboard, "ssjtb", SearchClipboard),
                (1, Clipboard, "jtbss", SearchClipboard),
            ] {
                panel.present(window,cx);
                panel.direct_press = Some((previous, 7));
                panel.search.update(cx, |input, cx| input.set_text(term, cx));
                assert!(panel.release_direct(previous, 7, cx).is_none());
                panel.set_query(term.into());
                assert_eq!(panel.header_actions()[slot], menu);
                panel.direct_press = Some((menu, 7));
                assert!(matches!(panel.release_direct(menu, 7, cx),
                    Some(PanelRequest::Direct(sent, _, 7)) if sent == menu));
                assert!(panel.release_direct(menu, 7, cx).is_none());
                panel.direct_press = Some((menu, 7));
                panel.search.update(cx, |input, cx| input.set_text("", cx));
                assert!(panel.release_direct(menu, 7, cx).is_none());
                panel.press_direct(menu, 7, cx);
                assert!(panel.direct_press.is_none());
                panel.set_query(String::new());
                type_query(panel, term, cx);
                panel.press_direct(menu, 7, cx);
                panel.finish_direct_click(menu, 7, window, cx);
                panel.finish_direct_click(menu, 7, window, cx);
                assert!(!panel.is_visible());
                assert!(matches!(rx.try_recv(), Ok(PanelRequest::Direct(sent, target, 7))
                    if sent == menu && target.foreground == direct_context().target.foreground));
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
