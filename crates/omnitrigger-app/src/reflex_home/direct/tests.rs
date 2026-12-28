use super::*;
use crate::{
    execution::CommandAction,
    external_action::ExternalAction,
    wheels::{WheelPosition, WheelSlot, Wheels},
};
use omnitrigger_actions::ActionCall;
use serde_json::{json, Value};

const RUN: &str = "quicker:runaction:12345678-1234-4abc-8def-0123456789ab";

pub(super) fn clipboard(input: Value) -> ActionSpec {
    ActionSpec::Invoke(ActionCall {
        package_id: "examples.n10-rust".into(),
        action_id: "toggle".into(),
        action_version: 1,
        input,
    })
}

pub(super) fn menu() -> ExternalAction {
    ExternalAction {
        provider: "Quicker".into(),
        command: CommandAction {
            program: r"C:\Synthetic Tools\QuickerStarter.exe".into(),
            args: vec![RUN.into()],
            working_directory: None,
        },
        disabled_reason: None,
    }
}

pub(super) fn slot(label: &str, action: ActionSpec) -> WheelSlot {
    WheelSlot {
        label: label.into(),
        action,
        position: None,
        scene: None,
    }
}

pub(super) fn wheel(old: &ActionSpec) -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        slot("剪贴板", old.clone()),
        slot("文件菜单", ActionSpec::External(menu())),
    ];
    wheel
}

pub(super) fn plugin(verb: Verb) -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
}

#[test]
fn replaces_only_the_action_in_each_layout_and_overlapping_scene() {
    let old = clipboard(json!({"profile": "product"}));
    let mut wheel = wheel(&old);
    for app in ["Chrome.EXE", "code.exe"] {
        wheel.copy_layout_to_application(None, app).unwrap();
    }
    let slots = &mut wheel.app_overrides[0].slots;
    for (i, slot) in slots.iter_mut().enumerate() {
        slot.position = Some(WheelPosition {
            ring: 1,
            sector: i as u8,
            sectors: 8,
            half_step: true,
        });
    }
    slots.push(WheelSlot {
        scene: Some("work".into()),
        ..slots[1].clone()
    });
    slots.push(WheelSlot {
        scene: Some("work".into()),
        ..slots[0].clone()
    });
    let mut expected = wheel.clone();
    let plan = Plan::new(&wheel, &old).unwrap();
    assert_eq!((plan.clips, plan.menus), (4, 4));
    for slots in std::iter::once(&mut expected.slots)
        .chain(expected.app_overrides.iter_mut().map(|app| &mut app.slots))
    {
        for item in slots {
            item.action = match item.label.as_str() {
                "剪贴板" => plugin(Verb::ClipToggle),
                "文件菜单" => plugin(Verb::FileMenu),
                _ => unreachable!(),
            };
        }
    }
    plan.apply(&mut wheel, Some(&old), |_| true).unwrap();
    assert_eq!(wheel, expected);
    assert!(Plan::new(&wheel, &old).is_none());
}

#[test]
fn requires_a_matching_named_product_toggle_even_when_a_menu_exists() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    source.slots[0].label = "自定义剪贴板".into();
    assert!(Plan::new(&source, &old).is_none());
    assert!(Plan::new(&wheel(&old), &clipboard(json!({"profile":"product"}))).is_none());
    let ActionSpec::Invoke(call) = old else {
        panic!()
    };
    for invalid in [
        ActionSpec::Notification,
        clipboard(json!({"profile":"script-test"})),
        clipboard(json!({"profile":"other"})),
        ActionSpec::Invoke(ActionCall {
            package_id: "other".into(),
            ..call.clone()
        }),
        ActionSpec::Invoke(ActionCall {
            action_id: "other".into(),
            ..call.clone()
        }),
        ActionSpec::Invoke(ActionCall {
            action_version: 2,
            ..call
        }),
    ] {
        assert!(Plan::new(&wheel(&invalid), &invalid).is_none());
    }
}

#[test]
fn custom_slots_and_other_databases_are_untouched_and_cannot_retarget_a_plan() {
    let old = clipboard(json!({}));
    let other = clipboard(json!({"profile":"product"}));
    let mut source = wheel(&old);
    source.slots.extend([
        slot("剪贴板", other.clone()),
        slot("剪贴板", clipboard(json!({"profile":"script-test"}))),
        slot(
            "剪贴板",
            clipboard(json!({"dataRoot":r"C:\Synthetic Data"})),
        ),
        slot("个人入口", old.clone()),
        slot("菜单别名", ActionSpec::External(menu())),
        slot("文件菜单", ActionSpec::ShowSearch),
    ]);
    let plan = Plan::new(&source, &old).unwrap();
    assert_eq!((plan.clips, plan.menus), (1, 1));
    let mut stale = source.clone();
    stale.slots[7].label = "已修改".into();
    let before = stale.clone();
    assert!(plan.apply(&mut stale, Some(&old), |_| true).is_err());
    assert_eq!(stale, before);
    // 另一份输入也命中一格，不能仅凭数量相等改写另一格。
    let mut current = source.clone();
    assert!(plan.apply(&mut current, Some(&other), |_| true).is_err());
    assert_eq!(current, source);
    plan.apply(&mut current, Some(&old), |_| true).unwrap();
    source.slots[0].action = plugin(Verb::ClipToggle);
    source.slots[1].action = plugin(Verb::FileMenu);
    assert_eq!(current, source);
}

#[test]
fn unrelated_disabled_or_nonstandard_launchers_never_become_file_menus() {
    let old = clipboard(json!({}));
    for change in [
        (|m: &mut ExternalAction| m.provider = "其他程序".into()) as fn(&mut ExternalAction),
        |m| m.command.program = "QuickerStarter.exe".into(),
        |m| m.command.program = r"C:\Tools\OtherQuickerStarter.exe".into(),
        |m| m.command.working_directory = Some(r"C:\Tools".into()),
        |m| m.disabled_reason = Some("已停用".into()),
        |m| m.command.args.clear(),
        |m| m.command.args.push("extra".into()),
        |m| m.command.args[0] = RUN.replace('-', ""),
        |m| m.command.args[0] = RUN.replace("4abc", "gabc"),
        |m| m.command.args[0] = "quicker:runaction:00000000-0000-0000-0000-000000000000".into(),
        |m| m.command.args[0] = RUN.replace("runaction", "run"),
        |m| m.command.args[0] = format!("{RUN}?extra"),
    ] {
        let mut invalid = menu();
        change(&mut invalid);
        let mut source = wheel(&old);
        source
            .slots
            .push(slot("文件菜单", ActionSpec::External(invalid)));
        let mut expected = source.clone();
        let plan = Plan::new(&source, &old).unwrap();
        assert_eq!((plan.clips, plan.menus), (1, 1));
        plan.apply(&mut source, Some(&old), |_| true).unwrap();
        expected.slots[0].action = plugin(Verb::ClipToggle);
        expected.slots[1].action = plugin(Verb::FileMenu);
        assert_eq!(source, expected);
    }
}

#[test]
fn different_valid_menu_commands_across_layouts_allow_only_clipboard_conversion() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    source
        .copy_layout_to_application(None, "chrome.exe")
        .unwrap();
    let mut second = menu();
    second.command.args[0] = RUN.replace("12345678", "87654321");
    source.app_overrides[0].slots[1].action = ActionSpec::External(second);
    let mut expected = source.clone();
    let plan = Plan::new(&source, &old).unwrap();
    assert_eq!((plan.clips, plan.menus), (2, 0));
    plan.apply(&mut source, Some(&old), |_| true).unwrap();
    expected.slots[0].action = plugin(Verb::ClipToggle);
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    assert_eq!(source, expected);
}

impl Workspace {
    /// 由独立进程中的临时 GPUI 窗口调用，无监听、无真实宿主。
    pub(crate) fn check_direct_review(&mut self, cx: &mut Context<Self>) {
        use crate::settings::reflex::{self, Request};
        let path = settings::path();
        let previous_cell = self.wheel_cell.take();
        let previous = settings::load_trigger_configuration(&path, true).unwrap();
        let mut triggers = previous.bindings.clone();
        let old = clipboard(json!({"dataRoot": r"C:\Synthetic Data"}));
        triggers[0].action = old.clone();
        triggers[0].enabled = true;
        triggers[1].action = ActionSpec::ShowWheel(crate::WheelActionRef {
            wheel_id: self.wheels.wheels[0].id.clone(),
        });
        triggers[1].enabled = true;
        let id = triggers[0].spec.id;
        settings::save_synced_configuration(
            &path,
            &previous,
            &triggers,
            &previous.excluded_applications,
        )
        .unwrap();
        self.reload_bindings(cx);
        let mut copy = self.wheels.clone();
        let mut source = wheel(&old);
        for app in ["one.exe", "two.exe", "three.exe", "four.exe", "five.exe"] {
            source.copy_layout_to_application(None, app).unwrap();
        }
        source.app_overrides[4].slots[1].label = "保留".into();
        copy.wheels[0] = source.clone();
        copy.save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(copy.clone(), cx);
        let (mut item, base) = reflex::for_edit(&path, id, self.triggers.bindings()).unwrap();
        item.action = plugin(Verb::ClipToggle);
        let request = Request {
            title: "剪贴板".into(),
            base: Some(base),
            changes: vec![reflex::binding_value(&item)],
        };
        // 隔离窗口只在内存中模拟已安装的插件，日常插件文件保持关闭。
        assert!(self.action_available(&item.action));
        reflex::stage_checked(&path, request, true, |_| panic!()).unwrap();
        self.reload_home(cx);
        let review = self.home.draft.as_ref().unwrap();
        assert!(self.direct_wheel_review(review, cx).is_some());
        let plan = Plan::new(&source, &old).unwrap();
        assert_eq!((plan.clips, plan.menus), (6, 5));
        let plan = Rc::new(history::Choice::new(plan, Some(id)));
        assert_eq!(plan.counts(), (5, 5));
        self.home.wheel_batch = Some(Review::History(plan.clone()));
        drop(self.history_review(&plan, cx));
        self.test_data = true;
        assert!(self.save_direct_wheel(&plan, cx).is_err());
        self.test_data = false;
        self.eaclip_changing = true;
        assert!(self.save_direct_wheel(&plan, cx).is_err());
        self.eaclip_changing = false;
        assert_eq!(Wheels::load(&path).unwrap(), copy);
        self.save_direct_wheel(&plan, cx).unwrap();
        assert!(self.save_direct_wheel(&plan, cx).is_err());
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(saved, self.wheels);
        assert_eq!(saved.wheels[0].slots[1].action, plugin(Verb::FileMenu));
        assert_eq!(saved.wheels[0].app_overrides[4], source.app_overrides[4]);
        assert!(self.home.wheel_batch.is_none());
        assert_eq!(
            saved.wheels[0].app_overrides[4].slots[1].action,
            ActionSpec::External(menu())
        );
        assert_eq!(settings::load_from(&path).unwrap(), triggers);
        self.confirm_home(cx).unwrap();
        triggers[0] = item;
        assert_eq!(settings::load_from(&path).unwrap(), triggers);
        assert_eq!(Wheels::load(&path).unwrap(), saved);

        // 用户先保存快捷键，原轮盘仍旧时，重进首页也能补齐；不同数据目录不合并。
        copy.save_changes(&path, &saved, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(copy.clone(), cx);
        self.reload_home(cx);
        assert!(self.home.draft.is_none());
        assert!(self.home_wheel_routes(cx).is_some());
        let mut mixed = source.clone();
        mixed.app_overrides[0].slots[0].action = clipboard(json!({"dataRoot":"other"}));
        let menus = self.remaining_history(&mixed).unwrap();
        assert_eq!((menus.clips, menus.menus), (0, 5));
        let remaining = Rc::new(history::Choice::new(
            self.remaining_history(&source).unwrap(),
            None,
        ));
        assert_eq!(remaining.counts(), (5, 5));
        let previous_page = self.page;
        self.page = crate::Page::Home;
        self.home.wheel_batch = Some(Review::History(remaining.clone()));
        assert!(self.save_direct_wheel(&plan, cx).is_err());
        assert!(self.save_home_pairs(&remaining, cx).is_err());
        self.home.wheel_batch = None;
        assert!(self.save_home_pairs(&plan, cx).is_err());
        self.eaclip_changing = true;
        assert!(self.save_home_pairs(&remaining, cx).is_err());
        self.eaclip_changing = false;
        assert_eq!(Wheels::load(&path).unwrap(), copy);
        self.save_home_pairs(&remaining, cx).unwrap();
        assert!(self.save_home_pairs(&remaining, cx).is_err());
        assert_eq!(Wheels::load(&path).unwrap(), saved);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        self.page = previous_page;
        let mut last =
            history::Choice::new(self.remaining_history(&saved.wheels[0]).unwrap(), None);
        assert_eq!(last.counts(), (0, 0));
        last.toggle(5);
        assert_eq!(last.counts(), (1, 0));
        let last = Rc::new(last);
        self.home.wheel_batch = Some(Review::History(last.clone()));
        self.save_direct_wheel(&last, cx).unwrap();
        assert!(self.home_wheel_routes(cx).is_none());
        self.check_independent_routes(&old, cx);
        self.check_history_additions(&old, cx);
        self.check_layout_saves(cx);
        self.check_common_saves(cx);
        self.check_chrome_review_saves(cx);
        self.check_retirement_saves(cx);
        self.wheel_cell = previous_cell;
        assert_eq!(settings::load_from(&path).unwrap(), triggers);
    }
}
