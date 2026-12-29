use super::*;
use crate::{
    reflex_home::direct::tests::{menu, slot},
    wheels::{WheelPosition, Wheels},
};

mod remaining;

fn fixture() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![slot("保留", ActionSpec::Notification)];
    for process in ["code.exe", "Chrome.EXE"] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    let slots = &mut wheel.app_overrides[1].slots;
    slots.clear();
    for (ring, sectors) in [(0, 8), (1, 16), (2, 8)] {
        for sector in 0..sectors {
            if matches!((ring, sector), (0, 5) | (1, 11 | 13..=15) | (2, 3)) {
                continue;
            }
            let label = match (ring, sector) {
                (0, 4) => "空白页",
                (0, 7) => "搜索选中",
                (1, 2) => "设置菜单",
                (1, 3) => "网页收藏",
                (1, 4) => "选中收藏",
                (1, 8) => "获取网址",
                (1, 9) => "超链接md",
                (1, 10) => "超链接两行",
                _ => "保留",
            };
            let action = if label == "保留" {
                ActionSpec::Notification
            } else {
                let mut entry = menu();
                entry.command.args[0] = format!(
                    "quicker:runaction:12345678-1234-4abc-8def-0123456789{:02x}",
                    slots.len()
                );
                ActionSpec::External(entry)
            };
            slots.push(WheelSlot {
                position: Some(WheelPosition {
                    ring,
                    sector,
                    sectors,
                    half_step: ring == 1,
                }),
                ..slot(label, action)
            });
        }
    }
    assert_eq!(slots.len(), 26);
    wheel.validate().unwrap();
    wheel
}

fn choice(wheel: &WheelDefinition) -> Choice {
    Choice::new(wheel, &settings::defaults()[0], |_| true).unwrap()
}

#[test]
fn chrome_defaults_keep_copy_search_and_settings_and_preserve_every_position() {
    let source = fixture();
    let draft = choice(&source);
    assert_eq!(draft.items.len(), 8);
    let preview = draft.preview();
    draft.check(&preview, |_| None).unwrap();
    assert_eq!(
        (preview.replacements, preview.added, preview.remaining),
        (5, 2, 3)
    );
    assert_eq!(preview.wheel.slots, source.slots);
    assert_eq!(preview.wheel.app_overrides[0], source.app_overrides[0]);
    let slots = &preview.wheel.app_overrides[1].slots;
    for (before, after) in source.app_overrides[1].slots.iter().zip(slots) {
        assert_eq!(before.position, after.position);
        if before.label == "网页收藏" {
            assert_eq!(after.label, Verb::SavePageLink.wheel_label());
            assert_eq!(after.action, direct(Verb::SavePageLink));
        } else {
            assert_eq!(before.label, after.label);
        }
        if matches!(
            before.label.as_str(),
            "搜索选中" | "设置菜单" | "选中收藏" | "保留"
        ) {
            assert_eq!(before, after);
        } else {
            assert_ne!(before.action, after.action);
        }
    }
    assert_eq!(slots[26].action, direct(Verb::FileMenu));
    assert_eq!(slots[27].action, direct(Verb::ClipToggle));
    let mut limited = Choice::new(&source, &settings::defaults()[0], |_| false).unwrap();
    assert!(!limited.add_history);
    assert!(limited.check(&limited.preview(), |_| None).is_err());
    let search = limited
        .items
        .iter()
        .position(|c| c.group == Group::Search)
        .unwrap();
    limited.selected[search] = true;
    let preview = limited.preview();
    assert_eq!((preview.replacements, preview.added), (1, 0));
    limited
        .check(&preview, |a| {
            (!matches!(a, ActionSpec::Selection(_))).then(|| "不可用".into())
        })
        .unwrap();
}

#[test]
fn full_chrome_switch_reuses_settings_position_once_and_can_fill_only_history_later() {
    let source = fixture();
    let mut draft = choice(&source);
    draft.selected.fill(true);
    draft.site = SearchSite::Google;
    let preview = draft.preview();
    assert_eq!(
        (preview.replacements, preview.added, preview.remaining),
        (8, 1, 0)
    );
    assert!(draft
        .check(&preview, |a| (*a == direct(Verb::ClipToggle))
            .then(|| "忙".into()))
        .is_err());
    draft.check(&preview, |_| None).unwrap();
    let slots = &preview.wheel.app_overrides[1].slots;
    let settings = source.app_overrides[1]
        .slots
        .iter()
        .position(|s| s.label == "设置菜单")
        .unwrap();
    assert_eq!(slots[settings].label, "文件菜单");
    assert_eq!(
        slots[settings].position,
        source.app_overrides[1].slots[settings].position
    );
    assert_eq!(slots[settings].action, direct(Verb::FileMenu));
    assert_eq!(slots[26].action, direct(Verb::ClipToggle));
    for verb in [Verb::SavePageLink, Verb::CollectCopy] {
        assert!(slots
            .iter()
            .any(|slot| slot.label == verb.wheel_label() && slot.action == direct(verb)));
    }
    for action in [
        direct(Verb::ClipToggle),
        direct(Verb::FileMenu),
        direct(Verb::CollectCopy),
        direct(Verb::SavePageLink),
        ActionSpec::Selection(SearchSite::Google.action()),
    ] {
        assert_eq!(slots.iter().filter(|s| s.action == action).count(), 1);
    }
    assert_eq!(
        slots
            .iter()
            .filter(|s| s.action == ActionSpec::Notification)
            .count(),
        18
    );
    assert!(!slots
        .iter()
        .any(|s| matches!(s.action, ActionSpec::External(_) | ActionSpec::Invoke(_))));
    assert!(Choice::new(&preview.wheel, &settings::defaults()[0], |_| true).is_none());
    draft.add_history = false;
    let later = choice(&draft.preview().wheel);
    assert!(later.items.is_empty());
    let complete = later.preview();
    assert_eq!((complete.replacements, complete.added), (0, 1));
    assert_eq!(complete.wheel, preview.wheel);
}

#[test]
fn scene_and_existing_search_destination_are_not_overwritten_on_site_switch() {
    let mut source = fixture();
    let slots = &mut source.app_overrides[1].slots;
    slots.push(WheelSlot {
        scene: Some("scene".into()),
        action: ActionSpec::Selection(SearchSite::Google.action()),
        ..slots[0].clone()
    });
    let mut draft = choice(&source);
    draft.selected.fill(true);
    draft.site = SearchSite::Google;
    let preview = draft.preview();
    assert!(draft
        .check(&preview, |_| None)
        .unwrap_err()
        .contains("已有相同"));
    draft.site = SearchSite::GoogleHk;
    let preview = draft.preview();
    draft.check(&preview, |_| None).unwrap();
    assert_eq!(
        preview.wheel.app_overrides[1].slots[26],
        source.app_overrides[1].slots[26]
    );
}

impl Workspace {
    pub(in crate::reflex_home::direct) fn check_chrome_review_saves(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        let before = std::fs::read(&path).unwrap();
        let original_page = self.page;
        let previous_cell = self.wheel_cell.take();
        self.page = crate::Page::Home;
        self.browser_connector_ui.simulate_installed(true);
        let mut initial = self.wheels.clone();
        initial.wheels[0] = fixture();
        initial
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(initial.clone(), cx);
        let first = Rc::new(self.chrome_choice(&initial.wheels[0]).unwrap());
        self.open_chrome_review(first.clone(), cx);
        assert!(self.showing_chrome(&first));
        drop(self.chrome_review(&first, cx));
        self.close_chrome_review(&first, cx);
        assert!(!self.showing_chrome(&first));
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        self.open_chrome_review(first.clone(), cx);
        self.edit_chrome_review(&first, |d| d.selected.fill(true), cx);
        let Some(Review::Chrome(current)) = &self.home.wheel_batch else {
            panic!()
        };
        let current = current.clone();
        self.close_chrome_review(&first, cx);
        assert!(self.save_chrome_review(&first, cx).is_err());
        assert!(self.showing_chrome(&current));
        assert_eq!(current.preview().remaining, 0);
        drop(self.chrome_review(&current, cx));
        self.browser_connector_ui.simulate_installed(false);
        assert!(self.save_chrome_review(&current, cx).is_err());
        self.browser_connector_ui.simulate_installed(true);
        self.eaclip_changing = true;
        assert!(self.save_chrome_review(&current, cx).is_err());
        self.eaclip_changing = false;
        let mut stale = current.as_ref().clone();
        Rc::make_mut(&mut stale.trigger).enabled = false;
        assert!(!self.chrome_source_matches(&stale));
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        let mut edited = initial.clone();
        edited.wheels[0].name = "另一个窗口".into();
        edited
            .save_changes(&path, &initial, &self.wheel_scenes)
            .unwrap();
        assert!(self.save_chrome_review(&current, cx).is_err());
        assert_eq!(Wheels::load(&path).unwrap(), edited);
        initial
            .save_changes(&path, &edited, &self.wheel_scenes)
            .unwrap();
        self.save_chrome_review(&current, cx).unwrap();
        assert!(self.save_chrome_review(&current, cx).is_err());
        let after = Wheels::load(&path).unwrap();
        assert_eq!(self.wheels, after);
        assert_eq!(after.wheels[0], current.preview().wheel);
        let undo = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&undo, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        self.check_remaining_chrome(cx);
        assert_eq!(before, std::fs::read(&path).unwrap());
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        self.browser_connector_ui.simulate_installed(false);
        self.wheel_cell = previous_cell;
        self.page = original_page;
    }
}
