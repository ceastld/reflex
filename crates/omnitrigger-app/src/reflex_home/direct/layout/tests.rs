use super::*;
use crate::{
    browser_actions::{BrowserAction, BrowserCommand},
    eaclip::Verb,
    execution::CommandAction,
    external_action::ExternalAction,
    plugins::PluginActionRef,
    wheels::{WheelPosition, WheelSlot, Wheels},
};

const DESKTOP: usize = 1;
const CHROME: usize = 3;

fn external(id: u8) -> ActionSpec {
    ActionSpec::External(ExternalAction {
        provider: "Quicker".into(),
        command: CommandAction {
            program: r"C:\Synthetic Tools\QuickerStarter.exe".into(),
            args: vec![format!(
                "quicker:runaction:12345678-1234-4abc-8def-0123456789{id:02x}"
            )],
            working_directory: None,
        },
        disabled_reason: None,
    })
}

fn browser(command: BrowserCommand) -> ActionSpec {
    ActionSpec::Browser(BrowserAction {
        command,
        profile: None,
    })
}

fn fixture(items: &[(&str, u8)]) -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = items
        .iter()
        .enumerate()
        .map(|(i, &(label, id))| WheelSlot {
            label: label.into(),
            action: external(id),
            position: Some(WheelPosition {
                ring: if i < 4 { 0 } else { 2 },
                sector: (i % 4) as u8,
                sectors: 4,
                half_step: i >= 4,
            }),
            scene: None,
        })
        .collect();
    for process in ["chrome", "@desktop", "msedge.exe", "Chrome.EXE"] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    wheel.validate().unwrap();
    wheel
}

#[test]
fn each_layout_converts_in_place_in_either_order_without_touching_scene_overrides() {
    let mut original = fixture(&[
        ("空白页", 1),
        ("重开", 2),
        ("获取网址", 3),
        ("超链接md", 4),
        ("超链接两行", 5),
        ("获取网址", 3),
        ("重开", 2),
        ("网页收藏", 6),
    ]);
    for (app, index) in [(CHROME, 0), (DESKTOP, 1), (CHROME, 7)] {
        let slots = &mut original.app_overrides[app].slots;
        slots.push(WheelSlot {
            scene: Some("work".into()),
            action: external(7),
            ..slots[index].clone()
        });
    }
    original.validate().unwrap();
    for order in [
        [Target::Chrome, Target::Desktop, Target::ChromeLink],
        [Target::ChromeLink, Target::Desktop, Target::Chrome],
    ] {
        let mut wheel = original.clone();
        let mut expected = original.clone();
        for target in order {
            let count = match &target {
                Target::Chrome => {
                    let slots = &mut expected.app_overrides[CHROME].slots;
                    slots[0].action = browser(BrowserCommand::OpenBlank);
                    slots[2].action = browser(BrowserCommand::CopyUrl);
                    slots[3].action = browser(BrowserCommand::CopyMarkdown);
                    slots[4].action = browser(BrowserCommand::CopyTitleUrl);
                    slots[5].action = browser(BrowserCommand::CopyUrl);
                    5
                }
                Target::ChromeLink => {
                    expected.app_overrides[CHROME].slots[7].action = direct(Verb::SavePageLink);
                    1
                }
                Target::Desktop => {
                    for i in [1, 6] {
                        expected.app_overrides[DESKTOP].slots[i].action =
                            ActionSpec::Plugin(PluginActionRef::eaclip(Verb::Reopen));
                    }
                    2
                }
            };
            let plan = LayoutPlan::new(&wheel, target).unwrap();
            assert_eq!(plan.len(), count);
            plan.apply(&mut wheel, |_| None).unwrap();
            assert_eq!(wheel, expected);
            assert!(plan.apply(&mut wheel, |_| None).is_err());
            assert_eq!(wheel, expected);
        }
        assert!(LayoutPlan::new(&wheel, Target::Chrome).is_none());
        assert!(LayoutPlan::new(&wheel, Target::ChromeLink).is_none());
        assert!(LayoutPlan::new(&wheel, Target::Desktop).is_none());
    }
}

#[test]
fn page_links_require_unambiguous_legacy_calls_and_leave_text_drafts_alone() {
    let mut wheel = fixture(&[
        ("网页收藏", 1),
        ("网页收藏", 2),
        ("获取网址", 1),
        ("空白页", 3),
    ]);
    assert!(LayoutPlan::new(&wheel, Target::ChromeLink).is_none());
    assert_eq!(LayoutPlan::new(&wheel, Target::Chrome).unwrap().len(), 1);
    wheel.app_overrides[CHROME].slots[2].action = external(4);
    assert!(LayoutPlan::new(&wheel, Target::ChromeLink).is_none());
    wheel.app_overrides[CHROME].slots[1].action = direct(Verb::CollectPage);
    let plan = LayoutPlan::new(&wheel, Target::ChromeLink).unwrap();
    assert_eq!(plan.len(), 1);
    let mut expected = wheel.clone();
    assert!(plan
        .apply(&mut wheel, |_| Some("连接器不可用".into()))
        .is_err());
    assert_eq!(wheel, expected);
    plan.apply(&mut wheel, |_| None).unwrap();
    expected.app_overrides[CHROME].slots[0].action = direct(Verb::SavePageLink);
    assert_eq!(wheel, expected);
}

#[test]
fn ambiguous_sources_and_reused_ids_skip_only_the_affected_operations() {
    let source = fixture(&[
        ("空白页", 1),
        ("获取网址", 2),
        ("超链接md", 2),
        ("空白页", 3),
        ("超链接两行", 4),
        ("重开", 5),
        ("重开", 6),
    ]);
    for reverse in [false, true] {
        let mut wheel = source.clone();
        if reverse {
            wheel.app_overrides[CHROME].slots.reverse();
        }
        assert!(LayoutPlan::new(&wheel, Target::Desktop).is_none());
        let mut expected = wheel.clone();
        let index = if reverse { 2 } else { 4 };
        expected.app_overrides[CHROME].slots[index].action = browser(BrowserCommand::CopyTitleUrl);
        let plan = LayoutPlan::new(&wheel, Target::Chrome).unwrap();
        assert_eq!(plan.len(), 1);
        plan.apply(&mut wheel, |_| None).unwrap();
        assert_eq!(wheel, expected);
        assert!(LayoutPlan::new(&wheel, Target::Chrome).is_none());
    }
}

#[test]
fn disabled_or_nonstandard_calls_do_not_change_or_block_a_valid_source() {
    let mut wheel = fixture(&[("空白页", 1), ("空白页", 2), ("空白页", 3), ("空白页", 4)]);
    let slots = &mut wheel.app_overrides[CHROME].slots;
    for (index, slot) in slots.iter_mut().enumerate() {
        let ActionSpec::External(old) = &mut slot.action else {
            panic!()
        };
        match index {
            0 => old.disabled_reason = Some("已停用".into()),
            1 => old.command.args.push("附加参数".into()),
            2 => old.command.working_directory = Some(r"C:\Tools".into()),
            _ => old.command.args[0] = "quicker:runaction:invalid".into(),
        }
    }
    assert!(LayoutPlan::new(&wheel, Target::Chrome).is_none());
    wheel.app_overrides[CHROME].slots[3].action = external(4);
    let mut expected = wheel.clone();
    expected.app_overrides[CHROME].slots[3].action = browser(BrowserCommand::OpenBlank);
    let plan = LayoutPlan::new(&wheel, Target::Chrome).unwrap();
    assert_eq!(plan.len(), 1);
    plan.apply(&mut wheel, |_| None).unwrap();
    assert_eq!(wheel, expected);
}

#[test]
fn a_stale_wheel_or_one_unavailable_destination_rejects_the_entire_change() {
    let original = fixture(&[("空白页", 1), ("重开", 2), ("获取网址", 3)]);
    let chrome = LayoutPlan::new(&original, Target::Chrome).unwrap();
    let desktop = LayoutPlan::new(&original, Target::Desktop).unwrap();
    let mut wheel = original.clone();
    for command in [BrowserCommand::OpenBlank, BrowserCommand::CopyUrl] {
        let blocked = browser(command);
        assert!(chrome
            .apply(&mut wheel, |action| (action == &blocked)
                .then(|| "不可用".into()))
            .is_err());
        assert_eq!(wheel, original);
    }
    assert!(desktop
        .apply(&mut wheel, |_| Some("未启用".into()))
        .is_err());
    assert_eq!(wheel, original);
    wheel.slots[0].label = "另一名称".into();
    let stale = wheel.clone();
    assert!(chrome.apply(&mut wheel, |_| None).is_err());
    assert_eq!(wheel, stale);
    assert!(desktop.apply(&mut wheel, |_| None).is_err());
    assert_eq!(wheel, stale);
}

impl Workspace {
    pub(in crate::reflex_home::direct) fn check_layout_saves(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let mut copy = self.wheels.clone();
        copy.wheels[0] = fixture(&[
            ("空白页", 1),
            ("获取网址", 2),
            ("超链接md", 3),
            ("超链接两行", 4),
            ("重开", 5),
            ("重开", 5),
            ("网页收藏", 6),
        ]);
        copy.save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(copy.clone(), cx);
        let chrome = LayoutPlan::new(&copy.wheels[0], Target::Chrome).unwrap();
        let link = LayoutPlan::new(&copy.wheels[0], Target::ChromeLink).unwrap();
        let desktop = LayoutPlan::new(&copy.wheels[0], Target::Desktop).unwrap();
        assert_eq!((chrome.len(), desktop.len()), (4, 2));
        assert!(self.home_wheel_routes(cx).is_some());
        assert!(self.save_direct_layout(&chrome, cx).is_err());
        assert!(self.save_direct_layout(&link, cx).is_err());
        assert_eq!(Wheels::load(&path).unwrap(), copy);
        self.browser_connector_ui.simulate_installed(true);
        self.test_data = true;
        assert!(self.home_wheel_routes(cx).is_none());
        assert!(self.save_direct_layout(&chrome, cx).is_err());
        assert!(self.save_direct_layout(&link, cx).is_err());
        self.test_data = false;
        let mut other = copy.clone();
        other.wheels[0].name = "另一个窗口修改".into();
        other
            .save_changes(&path, &copy, &self.wheel_scenes)
            .unwrap();
        assert!(self.save_direct_layout(&chrome, cx).is_err());
        assert_eq!(self.wheels, copy);
        assert_eq!(Wheels::load(&path).unwrap(), other);
        copy.save_changes(&path, &other, &self.wheel_scenes)
            .unwrap();
        self.save_direct_layout(&chrome, cx).unwrap();
        assert!(self.save_direct_layout(&desktop, cx).is_err());
        let latest = Wheels::load(&path).unwrap();
        assert_eq!(latest, self.wheels);
        assert_eq!(
            latest.wheels[0].app_overrides[DESKTOP],
            copy.wheels[0].app_overrides[DESKTOP]
        );
        let desktop = LayoutPlan::new(&latest.wheels[0], Target::Desktop).unwrap();
        self.save_direct_layout(&desktop, cx).unwrap();
        assert!(self.save_direct_layout(&link, cx).is_err());
        let mut expected = self.wheels.clone();
        let link = LayoutPlan::new(&expected.wheels[0], Target::ChromeLink).unwrap();
        self.eaclip_changing = true;
        assert!(self.save_direct_layout(&link, cx).is_err());
        self.eaclip_changing = false;
        assert_eq!(Wheels::load(&path).unwrap(), expected);
        self.save_direct_layout(&link, cx).unwrap();
        expected.wheels[0].app_overrides[CHROME].slots[6].action = direct(Verb::SavePageLink);
        assert_eq!(self.wheels, expected);
        assert_eq!(Wheels::load(&path).unwrap(), expected);
        // 旧调用全部换完后，仍可单独将菜单和剪贴板补到 Chrome 空位。
        let missing = crate::wheel_workspace::chrome_picker::history_additions(&expected.wheels[0]);
        assert_eq!(
            self.chrome_review_entry(&expected.wheels[0], 0, cx)
                .is_some(),
            !missing.is_empty()
        );
        assert!(self.retirement_entry(&expected.wheels[0], 1, cx).is_some());
        self.browser_connector_ui.simulate_installed(false);
    }
}
