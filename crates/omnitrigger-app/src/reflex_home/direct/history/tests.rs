use super::*;
use crate::{
    eaclip::Verb,
    reflex_home::direct::tests::{clipboard, menu, plugin, slot, wheel},
    wheels::WheelPosition,
};
use serde_json::json;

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
    choice.apply(&mut paired, &old).unwrap();
    assert_eq!(paired, expected);

    choice.toggle(2);
    assert_eq!(choice.counts(), (6, 5));
    choice.toggle(0);
    assert_eq!(choice.counts(), (5, 4));
    expected.slots.clone_from(&source.slots);
    expected.app_overrides[1].slots[0].action = plugin(Verb::ClipToggle);
    choice.apply(&mut source, &old).unwrap();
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
    choice.toggle(1);
    assert_eq!(choice.counts(), (0, 0));
    choice.toggle(2);
    assert_eq!(choice.counts(), (0, 1));
    choice.apply(&mut source, &old).unwrap();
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
    let mut choice = Choice::new(Plan::new(&source, &old).unwrap(), None);
    assert_eq!(choice.counts(), (1, 1));
    choice.toggle(1);
    assert_eq!(choice.counts(), (2, 1));
    let mut expected = source.clone();
    expected.slots[0].action = plugin(Verb::ClipToggle);
    expected.slots[1].action = plugin(Verb::FileMenu);
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    let mut ordinary = source.clone();
    choice.apply(&mut ordinary, &old).unwrap();
    assert_eq!(ordinary, expected);

    // 通用场景、应用场景是两行独立选择。仅额外勾选通用场景。
    choice.toggle(2);
    assert!(choice.label(2).contains("通用 · 场景格"));
    assert_eq!(choice.counts(), (3, 2));
    expected.slots[2].action = plugin(Verb::ClipToggle);
    expected.slots[3].action = plugin(Verb::FileMenu);
    choice.apply(&mut source, &old).unwrap();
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
    choice.apply(&mut source, &old).unwrap();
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
    assert!(choice.apply(&mut current, &old).is_err());
    assert_eq!(current, source);

    choice.toggle(0);
    let changed = clipboard(json!({"profile":"product"}));
    assert!(choice.apply(&mut current, &changed).is_err());
    assert_eq!(current, source);
    current.app_overrides[0].slots[1].label = "已改名".into();
    let before = current.clone();
    assert!(choice.apply(&mut current, &old).is_err());
    assert_eq!(current, before);
}
