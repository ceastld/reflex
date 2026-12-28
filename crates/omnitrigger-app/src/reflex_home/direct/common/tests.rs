use super::super::Review;
use super::*;
use crate::{
    execution::CommandAction,
    external_action::ExternalAction,
    wheels::{WheelPosition, WheelSlot, Wheels},
};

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

fn slot(label: &str, id: u8, sector: u8) -> WheelSlot {
    WheelSlot {
        label: label.into(),
        action: external(id),
        position: Some(WheelPosition {
            ring: 1,
            sector,
            sectors: 12,
            half_step: true,
        }),
        scene: None,
    }
}

fn fixture() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        slot("搜索选中", 1, 9),
        slot("打开网页", 2, 2),
        slot("书签菜单", 3, 6),
        slot("搜索选中", 1, 0),
    ];
    for app in ["Code.exe", "Chrome.EXE", "@desktop", "chrome"] {
        wheel.copy_layout_to_application(None, app).unwrap();
    }
    wheel
}

fn search(slots: &mut [WheelSlot], site: SearchSite) {
    for index in [0, 3] {
        slots[index].action = ActionSpec::Selection(site.action());
    }
}

#[test]
fn defaults_to_shared_chrome_and_desktop_with_hk_search_and_no_bookmarks() {
    let mut wheel = fixture();
    let batch = Batch::new(&wheel).unwrap();
    assert_eq!(batch.counts(), [6, 3, 0, 0, 0]);
    assert_eq!(batch.site, SearchSite::GoogleHk);
    let mut expected = wheel.clone();
    for slots in std::iter::once(&mut expected.slots).chain(
        expected.app_overrides[1..3]
            .iter_mut()
            .map(|app| &mut app.slots),
    ) {
        search(slots, SearchSite::GoogleHk);
        slots[1].action = ActionSpec::Selection(SelectionAction::OpenLinks {});
    }
    batch.apply(&mut wheel, |_| None).unwrap();
    assert_eq!(wheel, expected);
}

#[test]
fn layout_indices_and_kinds_can_be_selected_independently() {
    let mut wheel = fixture();
    let mut batch = Batch::new(&wheel).unwrap();
    for index in [0, 2, 3] {
        batch.toggle_layout(index);
    }
    assert_eq!(batch.counts(), [0; Kind::ALL.len()]);
    assert!(batch.apply(&mut wheel, |_| None).is_err());
    assert_eq!(wheel, fixture());
    batch.toggle_layout(1);
    batch.toggle_kind(Kind::Links);
    batch.toggle_kind(Kind::Bookmarks);
    batch.site = SearchSite::Google;
    assert_eq!(batch.counts(), [2, 0, 1, 0, 0]);
    let mut expected = wheel.clone();
    let code = &mut expected.app_overrides[0].slots;
    search(code, SearchSite::Google);
    code[2].action = direct(Verb::Bookmarks);
    batch.apply(&mut wheel, |_| None).unwrap();
    assert_eq!(wheel, expected);
}

#[test]
fn scene_overrides_and_nonstandard_sources_do_not_conflict_or_get_replaced() {
    let mut wheel = fixture();
    let mut scene = slot("搜索选中", 2, 9);
    scene.scene = Some("work".into());
    let mut disabled = slot("打开网页", 3, 1);
    let ActionSpec::External(entry) = &mut disabled.action else {
        panic!()
    };
    entry.disabled_reason = Some("已停用".into());
    let mut extra = slot("书签菜单", 1, 3);
    let ActionSpec::External(entry) = &mut extra.action else {
        panic!()
    };
    entry.command.args.push("extra".into());
    let mut custom = slot("搜索选中", 3, 4);
    custom.action = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
        url: "https://example.test/custom?q=%s".into(),
    });
    wheel
        .slots
        .extend([scene, disabled, extra, custom, slot("自定义搜索选中", 2, 5)]);
    wheel.validate().unwrap();
    let mut batch = Batch::new(&wheel).unwrap();
    batch.toggle_kind(Kind::Bookmarks);
    assert_eq!(batch.counts(), [6, 3, 3, 0, 0]);
    batch.toggle_layout(2);
    batch.toggle_layout(3);
    let mut expected = wheel.clone();
    search(&mut expected.slots, SearchSite::GoogleHk);
    expected.slots[1].action = ActionSpec::Selection(SelectionAction::OpenLinks {});
    expected.slots[2].action = direct(Verb::Bookmarks);
    batch.apply(&mut wheel, |_| None).unwrap();
    assert_eq!(wheel, expected);
}

#[test]
fn ambiguity_is_checked_across_the_whole_wheel_even_in_unselected_layouts() {
    let mut wheel = fixture();
    wheel.app_overrides[0].slots[0].action = external(8);
    let mut batch = Batch::new(&wheel).unwrap();
    batch.toggle_kind(Kind::Bookmarks);
    assert_eq!(batch.counts(), [0, 3, 3, 0, 0]);
    let mut copy = wheel.clone();
    batch.apply(&mut copy, |_| None).unwrap();
    assert_eq!(copy.slots[0], wheel.slots[0]);
    assert_eq!(
        copy.app_overrides[1].slots[3],
        wheel.app_overrides[1].slots[3]
    );
    for slots in std::iter::once(&mut wheel.slots)
        .chain(wheel.app_overrides.iter_mut().map(|app| &mut app.slots))
    {
        slots[2].action = external(2);
    }
    assert!(Batch::new(&wheel).is_none());
    assert!(Batch::new(&Wheels::default().wheels[0]).is_none());
}

#[test]
fn one_id_with_different_meanings_in_disjoint_layouts_cannot_be_used_for_either() {
    let mut wheel = fixture();
    // 仅 Code 布局把同一编号用于“书签菜单”，单看任何一个布局都没有冲突。
    for (index, slots) in std::iter::once(&mut wheel.slots)
        .chain(wheel.app_overrides.iter_mut().map(|app| &mut app.slots))
        .enumerate()
    {
        slots.remove(2);
        if index == 1 {
            slots[1].label = "书签菜单".into();
        }
    }
    let mut batch = Batch::new(&wheel).unwrap();
    batch.toggle_layout(1);
    batch.toggle_kind(Kind::Bookmarks);
    assert_eq!(batch.counts(), [8, 0, 0, 0, 0]);
    let mut expected = wheel.clone();
    for slots in std::iter::once(&mut expected.slots).chain(
        expected.app_overrides[..3]
            .iter_mut()
            .map(|app| &mut app.slots),
    ) {
        slots[0].action = ActionSpec::Selection(SearchSite::GoogleHk.action());
        slots[2].action = ActionSpec::Selection(SearchSite::GoogleHk.action());
    }
    batch.apply(&mut wheel, |_| None).unwrap();
    assert_eq!(wheel, expected);
}

#[test]
fn stale_source_empty_kinds_or_one_missing_target_never_partially_apply() {
    let original = fixture();
    let mut wheel = original.clone();
    let mut batch = Batch::new(&wheel).unwrap();
    batch.toggle_kind(Kind::Search);
    batch.toggle_kind(Kind::Links);
    assert_eq!(batch.counts(), [0; Kind::ALL.len()]);
    assert!(batch.apply(&mut wheel, |_| None).is_err());
    assert_eq!(wheel, original);
    for kind in [Kind::Search, Kind::Links, Kind::Bookmarks] {
        batch.toggle_kind(kind);
    }
    for blocked in [
        ActionSpec::Selection(SearchSite::GoogleHk.action()),
        ActionSpec::Selection(SelectionAction::OpenLinks {}),
        direct(Verb::Bookmarks),
    ] {
        assert!(batch
            .apply(&mut wheel, |action| (action == &blocked)
                .then(|| "不可用".into()))
            .is_err());
        assert_eq!(wheel, original);
    }
    wheel.app_overrides[0].slots.reverse();
    let stale = wheel.clone();
    assert!(batch.apply(&mut wheel, |_| None).is_err());
    assert_eq!(wheel, stale);
}

#[test]
fn collect_copy_requires_opt_in_and_preserves_text_actions_and_scene_slots() {
    let mut wheel = fixture();
    let mut scene = slot("选中收藏", 2, 4);
    scene.scene = Some("work".into());
    let mut text = slot("选中收藏", 4, 5);
    text.action = direct(Verb::CollectSelection);
    wheel.slots.extend([
        slot("选中收藏", 4, 4),
        scene,
        text,
        slot("复制选区收藏", 5, 7),
    ]);
    wheel.app_overrides[0].slots.push(slot("选中收藏", 4, 4));
    wheel.validate().unwrap();
    let mut batch = Batch::new(&wheel).unwrap();
    assert_eq!(batch.counts(), [6, 3, 0, 0, 0]);
    let target = direct(Verb::CollectCopy);
    let blocked = |a: &ActionSpec| (a == &target).then(|| "EaClip 不可用".to_owned());
    let mut defaults = wheel.clone();
    batch.apply(&mut defaults, blocked).unwrap();
    assert_eq!(&defaults.slots[4..], &wheel.slots[4..]);
    batch.toggle_kind(Kind::CollectCopy);
    assert_eq!(batch.counts(), [6, 3, 0, 1, 0]);
    let mut expected = wheel.clone();
    assert!(batch.apply(&mut wheel, blocked).is_err());
    assert_eq!(wheel, expected);
    batch.toggle_kind(Kind::Search);
    batch.toggle_kind(Kind::Links);
    batch.toggle_layout(1);
    assert_eq!(batch.counts(), [0, 0, 0, 2, 0]);
    batch
        .apply(&mut wheel, |action| {
            assert_eq!(action, &target);
            None
        })
        .unwrap();
    expected.slots[4].action = target.clone();
    expected.app_overrides[0].slots[4].action = target;
    assert_eq!(wheel, expected);
}

#[test]
fn collect_copy_alone_starts_off_and_can_be_deselected() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![slot("选中收藏", 4, 4)];
    let original = wheel.clone();
    let mut batch = Batch::new(&wheel).unwrap();
    assert!(batch.apply(&mut wheel, |_| None).is_err());
    batch.toggle_kind(Kind::CollectCopy);
    assert_eq!(batch.counts(), [0, 0, 0, 1, 0]);
    batch.toggle_kind(Kind::CollectCopy);
    assert!(batch.apply(&mut wheel, |_| None).is_err());
    assert_eq!(wheel, original);
}

#[test]
fn collect_copy_rejects_ambiguous_sources_even_outside_selected_layouts() {
    let mut wheel = fixture();
    wheel.slots.push(slot("选中收藏", 4, 4));
    wheel.app_overrides[0].slots.push(slot("选中收藏", 5, 4));
    let mut batch = Batch::new(&wheel).unwrap();
    batch.toggle_kind(Kind::CollectCopy);
    assert_eq!(batch.counts(), [6, 3, 0, 0, 0]);
    // 未选布局的旧收藏与“打开网页”共用编号时，两种候选都须退出。
    wheel.app_overrides[0].slots[4].action = external(2);
    let mut batch = Batch::new(&wheel).unwrap();
    batch.toggle_kind(Kind::CollectCopy);
    assert_eq!(batch.counts(), [6, 0, 0, 0, 0]);
    assert!(batch.cells.iter().all(|c| c.kind != Kind::CollectCopy));
}

#[test]
fn selected_link_is_opt_in_and_keeps_chrome_shell_scene_and_unselected_slots() {
    let mut wheel = Wheels::default().wheels.remove(0);
    let mut scene = slot("网页收藏", 7, 5);
    scene.scene = Some("work".into());
    wheel.slots = vec![slot("网页收藏", 5, 5), scene];
    for process in [
        "Chrome.EXE",
        "chrome",
        "@desktop",
        "@taskbar",
        "Code.exe",
        "WINWORD.EXE",
        "excel.exe",
    ] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    wheel.validate().unwrap();
    let mut batch = Batch::new(&wheel).unwrap();
    let mut expected = wheel.clone();
    assert!(batch.apply(&mut wheel, |_| None).is_err());
    batch.toggle_kind(Kind::SaveSelectedLink);
    assert_eq!(batch.counts(), [0, 0, 0, 0, 1]);
    for layout in [1, 4, 5, 6] {
        batch.toggle_layout(layout);
    }
    assert_eq!(batch.counts(), [0, 0, 0, 0, 3]);
    assert!(batch
        .apply(&mut wheel, |_| Some("EaClip 不可用".into()))
        .is_err());
    assert_eq!(wheel, expected);
    batch.apply(&mut wheel, |_| None).unwrap();
    expected.slots[0].action = direct(Verb::SaveSelectedLink);
    for index in [4, 5] {
        expected.app_overrides[index].slots[0].action = direct(Verb::SaveSelectedLink);
    }
    assert_eq!(wheel, expected);
    assert!(batch.apply(&mut wheel, |_| None).is_err());
}

#[test]
fn selected_link_rejects_ambiguous_sources_and_existing_targets() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![slot("网页收藏", 5, 5)];
    wheel
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    wheel.app_overrides[0].slots[0].action = external(6);
    assert!(Batch::new(&wheel).is_none());
    wheel.app_overrides[0].slots[0] = slot("自定义收藏", 5, 5);
    assert!(Batch::new(&wheel).is_none());
    wheel.app_overrides[0].slots[0] = slot("打开网页", 5, 5);
    assert!(Batch::new(&wheel).is_none());
    wheel.app_overrides.clear();
    let mut saved = slot("改名后的入口", 9, 1);
    saved.action = direct(Verb::SaveSelectedLink);
    saved.scene = Some("work".into());
    wheel.slots.push(saved);
    assert!(Batch::new(&wheel).is_none());
    wheel.slots.truncate(1);
    let ActionSpec::External(entry) = &mut wheel.slots[0].action else {
        panic!()
    };
    entry.command.args.push("extra".into());
    assert!(Batch::new(&wheel).is_none());
}

impl crate::Workspace {
    /// 只由临时目录的隐藏 GPUI 窗口调用。包含一个不参与替换的独立应用。
    pub(in crate::reflex_home::direct) fn check_common_saves(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) {
        let path = crate::settings::path();
        let previous = std::fs::read(&path).unwrap();
        let mut copy = self.wheels.clone();
        let wheel = &mut copy.wheels[0];
        wheel.slots = vec![
            slot("搜索选中", 1, 2),
            slot("打开网页", 2, 4),
            slot("书签菜单", 3, 7),
            slot("选中收藏", 4, 3),
            slot("网页收藏", 5, 8),
        ];
        wheel.app_overrides.clear();
        for app in [
            "chrome.exe",
            "first.exe",
            "@desktop",
            "second.exe",
            "skip.exe",
            "third.exe",
        ] {
            wheel.copy_layout_to_application(None, app).unwrap();
        }
        wheel.app_overrides[0].slots.truncate(1);
        wheel.app_overrides[2].slots.truncate(4);
        let mut batch = Batch::new(wheel).unwrap();
        assert_eq!(batch.counts(), [3, 2, 0, 0, 0]);
        for index in [2, 4, 6] {
            batch.toggle_layout(index);
        }
        assert_eq!(batch.counts(), [6, 5, 0, 0, 0]);
        batch.toggle_kind(Kind::Bookmarks);
        assert_eq!(batch.counts(), [6, 5, 5, 0, 0]);
        let initial = Rc::new(batch);
        copy.save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(copy.clone(), cx);
        self.open_common_batch(&initial, cx);
        self.close_common_batch(&initial, cx);
        assert!(self.home.wheel_batch.is_none());
        let stale = Rc::new((*initial).clone());
        self.open_common_batch(&stale, cx);
        self.update_batch(&stale, |b| b.site = SearchSite::Google, cx);
        let Some(Review::Common(current)) = &self.home.wheel_batch else {
            panic!("应保留选区与书签草稿");
        };
        assert_eq!(current.site, SearchSite::Google);
        let current = current.clone();
        self.update_batch(
            &current,
            |b| {
                b.site = SearchSite::GoogleHk;
                b.toggle_kind(Kind::CollectCopy);
                b.toggle_kind(Kind::SaveSelectedLink);
            },
            cx,
        );
        let Some(Review::Common(batch)) = &self.home.wheel_batch else {
            panic!("切换站点后应保留草稿");
        };
        let batch = batch.clone();
        assert_eq!(batch.counts(), [6, 5, 5, 5, 4]);
        // 旧按钮即使引用同一份来源轮盘，也不能重开、编辑或关闭当前草稿。
        self.home.notice = Some("仍在核对".into());
        self.open_common_batch(&initial, cx);
        self.update_batch(&stale, |_| panic!("旧草稿不能修改当前选择"), cx);
        self.close_common_batch(&initial, cx);
        assert!(self.save_wheel_batch(&stale, cx).is_err());
        assert_eq!(self.home.notice.as_deref(), Some("仍在核对"));
        let _ = self.wheel_batch_review(&batch, cx);
        self.browser_connector_ui.simulate_installed(false);
        assert!(batch.check(|a| self.action_unavailable_reason(a)).is_ok());
        self.eaclip_changing = true;
        assert!(self.save_wheel_batch(&batch, cx).is_err());
        self.eaclip_changing = false;
        self.test_data = true;
        assert!(self.save_wheel_batch(&batch, cx).is_err());
        self.test_data = false;
        assert_eq!(Wheels::load(&path).unwrap(), copy);
        self.save_wheel_batch(&batch, cx).unwrap();
        assert!(self.home.wheel_batch.is_none());
        assert!(self.save_wheel_batch(&batch, cx).is_err());
        let disk = Wheels::load(&path).unwrap();
        assert_eq!(disk, self.wheels);
        assert_eq!(std::fs::read(&path).unwrap(), previous);
        let after = &disk.wheels[0];
        assert_eq!(after.app_overrides[4], copy.wheels[0].app_overrides[4]);
        assert_eq!(
            after.slots[0].action,
            ActionSpec::Selection(SearchSite::GoogleHk.action())
        );
        assert_eq!(
            after.slots[1].action,
            ActionSpec::Selection(SelectionAction::OpenLinks {})
        );
        assert_eq!(after.slots[2].action, direct(Verb::Bookmarks));
        assert_eq!(after.slots[3].action, direct(Verb::CollectCopy));
        assert_eq!(after.slots[4].action, direct(Verb::SaveSelectedLink));
        for (i, app) in after.app_overrides.iter().enumerate() {
            if i != 4 {
                assert_eq!(&app.slots[..], &after.slots[..app.slots.len()]);
            }
        }
        self.browser_connector_ui.simulate_installed(false);
    }
}
