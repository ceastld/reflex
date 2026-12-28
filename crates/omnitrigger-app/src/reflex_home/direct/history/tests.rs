use super::*;
use crate::{
    eaclip::Verb,
    reflex_home::direct::tests::{clipboard, menu, plugin, slot, wheel},
    wheels::WheelPosition,
};
use serde_json::json;

impl Choice {
    pub(in crate::reflex_home::direct) fn toggle(&mut self, index: usize) {
        self.rows[index].toggle(Verb::FileMenu);
        self.rows[index].toggle(Verb::ClipToggle);
    }
}

fn crowded_layout(old: &ActionSpec) -> WheelDefinition {
    let mut source = wheel(old);
    for app in ["one.exe", "two.exe", "three.exe", "four.exe", "Chrome.EXE"] {
        source.copy_layout_to_application(None, app).unwrap();
    }
    let slots = &mut source.app_overrides[4].slots;
    slots.clear();
    for (ring, sectors) in [(0, 8), (1, 16), (2, 8)] {
        for sector in 0..sectors {
            if matches!((ring, sector), (0, 5) | (1, 11 | 13..=15) | (2, 3)) {
                continue;
            }
            slots.push(WheelSlot {
                position: Some(WheelPosition {
                    ring,
                    sector,
                    sectors,
                    half_step: ring == 1,
                }),
                ..slot("保留", ActionSpec::Notification)
            });
        }
    }
    assert_eq!(slots.len(), 26);
    source.validate().unwrap();
    source
}

impl Workspace {
    /// 仅用于隐藏的 GPUI 测试窗口，验证临时配置写入与重新加载。
    pub(in crate::reflex_home::direct) fn check_history_additions(
        &mut self,
        old: &ActionSpec,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        let mut before = self.wheels.clone();
        let source = crowded_layout(old);
        before.wheels[0] = source.clone();
        before
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        self.check_chrome_history_picker(&source, cx);
        let mut choice = self.history_choice(self.remaining_history(&source).unwrap(), None);
        assert!(choice.chrome_trigger.is_some());
        assert_eq!(choice.additions().count(), 0);
        choice.add_chrome[0] = true;
        assert_eq!(choice.counts(), (5, 6));
        let mut menu_only = source.clone();
        choice.apply(&mut menu_only, Some(old)).unwrap();
        assert_eq!(&menu_only.app_overrides[4].slots[26..], &choice.chrome[..1]);
        choice.choose_pairs(Some(Verb::ClipToggle));
        assert_eq!(choice.counts(), (5, 0));
        assert_eq!(choice.additions().count(), 0);
        choice.choose_pairs(None);
        choice.add_chrome.fill(true);
        let choice = Rc::new(choice);
        assert_eq!(choice.counts(), (6, 6));
        self.home.wheel_batch = Some(Review::History(choice.clone()));
        drop(self.history_review(&choice, cx));
        self.eaclip_changing = true;
        assert!(self.save_direct_wheel(&choice, cx).is_err());
        self.eaclip_changing = false;
        assert_eq!(crate::Wheels::load(&path).unwrap(), before);
        self.save_direct_wheel(&choice, cx).unwrap();
        assert!(self.save_direct_wheel(&choice, cx).is_err());
        let saved = crate::Wheels::load(&path).unwrap();
        let slots = &saved.wheels[0].app_overrides[4].slots;
        assert_eq!(slots[..26], source.app_overrides[4].slots);
        assert_eq!(slots[26..], *choice.chrome);
        assert_eq!(saved, self.wheels);
        assert_eq!(saved.wheels[0].slots[0].action, plugin(Verb::ClipToggle));
        assert_eq!(saved.wheels[0].slots[1].action, plugin(Verb::FileMenu));
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        let previous = self.page;
        self.page = crate::Page::Home;
        let record = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&record, cx).unwrap();
        assert_eq!(crate::Wheels::load(&path).unwrap(), before);
        assert_eq!(self.wheels, before);
        self.check_proposed_routes(cx);
        self.page = previous;
    }
}

#[test]
fn home_confirm_lists_only_paired_ordinary_layouts_and_never_adds_slots() {
    let old = clipboard(json!({}));
    let mut source = crowded_layout(&old);
    source.app_overrides[0].process = "@desktop".into();
    source.app_overrides[1].slots[1].label = "另一个菜单".into();
    // 场景行只有在存在真实候选时才可勾选。
    for (sector, slot) in source.slots.iter_mut().enumerate() {
        slot.position = Some(WheelPosition {
            ring: 1,
            sector: sector as u8,
            sectors: 8,
            half_step: false,
        });
    }
    source.slots.push(WheelSlot {
        scene: Some("work".into()),
        ..source.slots[0].clone()
    });
    source.validate().unwrap();
    let plan = || Plan::new(&source, &old).unwrap();
    assert!(Choice::new(plan(), Some(1)).paired_layouts().is_none());
    let mut choice = Choice::new(plan(), None);
    assert_eq!(
        choice.paired_layouts().as_deref(),
        Some("通用、桌面、three.exe、four.exe")
    );
    assert_eq!(choice.replacements(), (4, 4));
    assert_eq!(choice.additions().count(), 0);
    choice.add_chrome.fill(true);
    assert!(choice.paired_layouts().is_none());
    choice.add_chrome.fill(false);
    for index in [0, 2, 6] {
        choice.toggle(index);
        assert!(choice.paired_layouts().is_none());
        choice.toggle(index);
    }
    let mut duplicate = source.slots[0].clone();
    duplicate.position.as_mut().unwrap().sector = 2;
    source.slots.push(duplicate);
    assert!(Choice::new(Plan::new(&source, &old).unwrap(), None)
        .paired_layouts()
        .is_none());
}

#[test]
fn ambiguous_ordinary_names_require_details_even_for_unrelated_actions() {
    let old = clipboard(json!({}));
    for (app, extra) in [
        (false, slot(" 文件菜单　", plugin(Verb::FileMenu))),
        (true, slot("剪贴板", ActionSpec::Notification)),
    ] {
        let mut source = wheel(&old);
        source
            .copy_layout_to_application(None, "Chrome.exe")
            .unwrap();
        if app {
            source.app_overrides[0].slots.push(extra.clone());
        } else {
            source.slots.push(extra.clone());
        }
        source.validate().unwrap();
        let choice = Choice::new(Plan::new(&source, &old).unwrap(), None);
        assert_eq!(choice.counts(), (2, 2));
        assert!(choice.paired_layouts().is_none());
        // 详细核对仍可替换原候选，并保留同名的其他动作。
        choice.apply(&mut source, Some(&old)).unwrap();
        let slots = if app {
            &source.app_overrides[0].slots
        } else {
            &source.slots
        };
        assert_eq!(slots[2], extra);
    }
}

#[test]
fn home_pair_button_tracks_the_wheel_and_loaded_snapshot_without_parameters() {
    let old = clipboard(json!({"dataRoot":"PRIVATE"}));
    let mut source = wheel(&old);
    let choice = |wheel: &WheelDefinition| Choice::new(Plan::new(wheel, &old).unwrap(), None);
    let id = choice(&source).pair_button_id(4);
    assert!(!id.contains("PRIVATE"));
    assert_eq!(id, choice(&source).pair_button_id(4));
    assert_ne!(id, choice(&source).pair_button_id(5));
    source.id = "another-wheel".into();
    assert_ne!(id, choice(&source).pair_button_id(4));
}

#[test]
fn chrome_supplement_and_replacements_share_one_review_without_moving_the_original_slots() {
    let old = clipboard(json!({}));
    let source = crowded_layout(&old);
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), None);
    assert_eq!(choice.chrome.len(), 2);
    assert_eq!(choice.counts(), (5, 5));
    assert_eq!(choice.save_label(), "原位替换 10 格");
    assert_eq!(
        choice.chrome_preview(),
        "文件菜单在外圈右下，剪贴板在内圈左下"
    );
    let mut replaced = source.clone();
    choice.apply(&mut replaced, Some(&old)).unwrap();
    assert_eq!(replaced.app_overrides[4], source.app_overrides[4]);

    choice.add_chrome.fill(true);
    assert_eq!(choice.counts(), (6, 6));
    assert_eq!(choice.save_label(), "替换 10 格，新增 2 格");
    let mut combined = source.clone();
    choice.apply(&mut combined, Some(&old)).unwrap();
    let extra = combined.app_overrides[4].slots.split_off(26);
    assert_eq!(combined, replaced);
    assert_eq!(extra.len(), 2);
    assert_eq!(extra[0].action, plugin(Verb::FileMenu));
    assert_eq!(extra[1].action, plugin(Verb::ClipToggle));
    assert!(extra.iter().all(|slot| slot.scene.is_none()));
    for index in 0..5 {
        choice.toggle(index);
    }
    assert_eq!(choice.counts(), (1, 1));
    assert_eq!(choice.save_label(), "在 Chrome 新增 2 格");
    let mut only_chrome = source.clone();
    choice.apply(&mut only_chrome, Some(&old)).unwrap();
    assert!(chrome_picker::history_additions(&only_chrome).is_empty());
    assert_eq!(only_chrome.app_overrides[4].slots.split_off(26), extra);
    assert_eq!(only_chrome, source);
    choice.add_chrome.fill(false);
    assert!(choice.apply(&mut only_chrome, Some(&old)).is_err());
    assert_eq!(only_chrome, source);
}

#[test]
fn stale_chrome_preview_or_occupied_scene_cannot_partially_apply() {
    let old = clipboard(json!({}));
    let source = crowded_layout(&old);
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), Some(19));
    choice.add_chrome.fill(true);
    let mut changed = source.clone();
    changed.app_overrides[4].slots.push(WheelSlot {
        scene: Some("work".into()),
        position: choice.chrome[0].position,
        ..slot("工作", ActionSpec::Notification)
    });
    let before = changed.clone();
    assert!(choice.apply(&mut changed, Some(&old)).is_err());
    assert_eq!(changed, before);
    let mut refreshed = Choice::new(Plan::new(&changed, &old).unwrap(), Some(19));
    refreshed.add_chrome.fill(true);
    refreshed.apply(&mut changed, Some(&old)).unwrap();
    assert_eq!(
        changed.app_overrides[4].slots[..27],
        before.app_overrides[4].slots
    );
    assert!(changed.app_overrides[4].slots[27..]
        .iter()
        .all(|s| s.position != choice.chrome[0].position));

    let mut unchanged = source.clone();
    Rc::make_mut(&mut choice.chrome)[0].position = None;
    assert!(choice.apply(&mut unchanged, Some(&old)).is_err());
    assert_eq!(unchanged, source);
}

#[test]
fn six_clipboards_and_five_menus_default_to_the_five_paired_layouts() {
    let old = clipboard(json!({"profile":"product"}));
    let mut source = wheel(&old);
    for app in ["one.exe", "two.exe", "three.exe", "four.exe", "five.exe"] {
        source.copy_layout_to_application(None, app).unwrap();
    }
    source.app_overrides[1].slots[1].label = "保留菜单".into();
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), Some(17));
    assert_eq!(choice.counts(), (5, 5));
    let mut expected = source.clone();
    for slots in std::iter::once(&mut expected.slots)
        .chain(expected.app_overrides.iter_mut().map(|app| &mut app.slots))
        .filter(|slots| slots[1].label == "文件菜单")
    {
        slots[0].action = plugin(Verb::ClipToggle);
        slots[1].action = plugin(Verb::FileMenu);
    }
    let mut paired = source.clone();
    choice.apply(&mut paired, Some(&old)).unwrap();
    assert_eq!(paired, expected);

    choice.toggle(2);
    assert_eq!(choice.counts(), (6, 5));
    choice.toggle(0);
    assert_eq!(choice.counts(), (5, 4));
    expected.slots.clone_from(&source.slots);
    expected.app_overrides[1].slots[0].action = plugin(Verb::ClipToggle);
    choice.apply(&mut source, Some(&old)).unwrap();
    assert_eq!(source, expected);
}

#[test]
fn unpaired_layouts_require_explicit_selection_and_keep_original_indices() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    for app in ["other.exe", "menu.exe"] {
        source.copy_layout_to_application(None, app).unwrap();
    }
    source.slots.remove(1);
    source.app_overrides[0].slots = vec![slot("自定义", old.clone())];
    source.app_overrides[1].slots.remove(0);
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), None);
    let mut expected = source.clone();
    assert_eq!(choice.counts(), (0, 0));
    assert!(choice.paired_layouts().is_none());
    choice.toggle(1);
    assert_eq!(choice.counts(), (0, 0));
    choice.toggle(2);
    assert_eq!(choice.counts(), (0, 1));
    choice.apply(&mut source, Some(&old)).unwrap();
    expected.app_overrides[1].slots[0].action = plugin(Verb::FileMenu);
    assert_eq!(source, expected);
}

#[test]
fn ordinary_layout_toggles_ignore_scene_pairs_at_the_same_positions() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    for i in 0..2 {
        source.slots[i].position = Some(WheelPosition {
            ring: 1,
            sector: i as u8,
            sectors: 8,
            half_step: true,
        });
        let mut overlay = source.slots[i].clone();
        overlay.scene = Some("work".into());
        source.slots.push(overlay);
    }
    source
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    source.app_overrides[0].slots[1].label = "自定义".into();
    source.app_overrides[0].slots.push(WheelSlot {
        position: Some(WheelPosition {
            ring: 1,
            sector: 2,
            sectors: 8,
            half_step: true,
        }),
        ..slot(" 剪贴板 ", ActionSpec::Notification)
    });
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), None);
    assert_eq!(choice.counts(), (1, 1));
    assert_eq!(choice.paired_layouts().as_deref(), Some("通用"));
    choice.toggle(1);
    assert_eq!(choice.counts(), (2, 1));
    let mut expected = source.clone();
    expected.slots[0].action = plugin(Verb::ClipToggle);
    expected.slots[1].action = plugin(Verb::FileMenu);
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    let mut ordinary = source.clone();
    choice.apply(&mut ordinary, Some(&old)).unwrap();
    assert_eq!(ordinary, expected);

    // 通用场景、应用场景是两行独立选择。仅额外勾选通用场景。
    choice.toggle(2);
    assert!(choice.label(2).contains("通用 · 场景格"));
    assert_eq!(choice.counts(), (3, 2));
    expected.slots[2].action = plugin(Verb::ClipToggle);
    expected.slots[3].action = plugin(Verb::FileMenu);
    choice.apply(&mut source, Some(&old)).unwrap();
    assert_eq!(source, expected);
}

#[test]
fn competing_menu_in_unselected_layout_blocks_all_menu_changes() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    source
        .copy_layout_to_application(None, "other.exe")
        .unwrap();
    let mut other = menu();
    other.command.args[0] = other.command.args[0].replace("12345678", "87654321");
    source.app_overrides[0].slots[1].action = ActionSpec::External(other);
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), None);
    assert_eq!(choice.counts(), (0, 0));
    choice.toggle(0);
    assert_eq!(choice.counts(), (1, 0));
    let mut expected = source.clone();
    expected.slots[0].action = plugin(Verb::ClipToggle);
    choice.apply(&mut source, Some(&old)).unwrap();
    assert_eq!(source, expected);
}

#[test]
fn empty_or_stale_choices_never_partially_modify_the_wheel() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    source
        .copy_layout_to_application(None, "other.exe")
        .unwrap();
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), Some(42));
    choice.toggle(0);
    choice.toggle(1);
    assert_eq!(choice.counts(), (0, 0));
    let mut current = source.clone();
    assert!(choice.apply(&mut current, Some(&old)).is_err());
    assert_eq!(current, source);

    choice.toggle(0);
    let changed = clipboard(json!({"profile":"product"}));
    assert!(choice.apply(&mut current, Some(&changed)).is_err());
    assert_eq!(current, source);
    current.app_overrides[0].slots[1].label = "已改名".into();
    let before = current.clone();
    assert!(choice.apply(&mut current, Some(&old)).is_err());
    assert_eq!(current, before);
}
