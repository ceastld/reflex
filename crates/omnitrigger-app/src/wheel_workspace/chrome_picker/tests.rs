use super::*;
use crate::{
    selection_actions::SelectionAction, wheel_workspace::position_slots, wheels::WheelActionRef,
};

impl Workspace {
    pub(crate) fn check_chrome_history_picker(
        &mut self,
        wheel: &WheelDefinition,
        cx: &mut Context<Self>,
    ) {
        assert!(!self.test_data && !self.browser_connector_ui.installed());
        let mut picker = Picker::new(wheel, None, CHROME.into(), false);
        for index in 12..picker.choices().len() {
            assert!(self
                .can_choose_chrome_action(&picker.choices()[index])
                .is_ok());
            self.eaclip_changing = true;
            assert!(self
                .can_choose_chrome_action(&picker.choices()[index])
                .is_err());
            self.eaclip_changing = false;
            self.test_data = true;
            assert!(self
                .can_choose_chrome_action(&picker.choices()[index])
                .is_err());
            self.test_data = false;
            if index < 14 {
                picker.toggle(index);
            }
        }
        let extra = history_additions(wheel);
        let slots = picker.slots().unwrap();
        assert_eq!(slots[picker.original().len()..], extra);
        drop(self.render_chrome_picker(&Rc::new(picker), 340., cx));
        #[cfg(windows)]
        self.check_chrome_search_entry(wheel, cx);
    }

    /// 复用 isolated_extension_ui 的隐藏工作区。只在内存中构造两个目标轮盘。
    #[cfg(windows)]
    fn check_chrome_search_entry(&mut self, wheel: &WheelDefinition, cx: &mut Context<Self>) {
        use crate::{settings, Page};
        assert!(!self.listen && self.backend.is_none());
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let before = self.wheels.clone();
        let bindings = self.triggers.bindings().to_vec();
        let runs = self.manual_run_count;
        let page = self.page;
        let error = self.error.take();
        let selected = self.wheel_selected.clone();
        let scope = self.wheel_scope.clone();
        let cell = self.wheel_cell;
        let slot = self.wheel_slot_selected;
        let name = self.wheel_name.read(cx).text();
        let label = self.wheel_slot_label.read(cx).text();
        let copy_target = self.wheel_copy_target.read(cx).text();
        let shortcut = self.wheel_slot_shortcut.read(cx).text();

        let mut first = wheel.clone();
        first.remove_application_layout(CHROME).unwrap();
        first.id = "chrome-new-layout".into();
        first.name = "未配置 Chrome".into();
        let mut existing = wheel.clone();
        let app = existing
            .app_overrides
            .iter_mut()
            .find(|app| app.process.eq_ignore_ascii_case(CHROME))
            .unwrap();
        let process = app.process.clone();
        let occupied = &mut app.slots[0];
        let position = occupied.position.unwrap();
        occupied.label = "自定义名称".into();
        occupied.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
        let stale = ChromeTarget::from_workspace(&existing, self);
        self.wheels.wheels = vec![first, existing];
        let source = self.wheels.clone();
        let mut replaced = source.clone();
        replaced.wheels[1].app_overrides[0].slots[0].action = ActionSpec::Notification;
        self.replace_wheels(replaced, cx);
        let requested = eaclip_request("wjcd、jtb").unwrap();
        assert!(self.open_chrome_wheel(&stale, &requested, cx).is_err());
        assert!(self.chrome_picker.is_none());
        self.replace_wheels(source.clone(), cx);
        let fresh = ChromeTarget::from_workspace(&source.wheels[0], self);
        let current = ChromeTarget::from_workspace(&source.wheels[1], self);
        self.select_wheel(fresh.id.clone(), cx);
        self.page = Page::Actions;

        // 列表生成后改名，旧结果不能切页或打开另一个目标。
        self.wheels.wheels[1].name.push('改');
        assert!(self.open_chrome_wheel(&current, &requested, cx).is_err());
        assert_eq!(self.page, Page::Actions);
        assert!(self.chrome_picker.is_none());
        self.wheels = source.clone();
        self.open_chrome_wheel(&current, &requested, cx).unwrap();
        assert_eq!(self.page, Page::Wheels);
        assert_eq!(self.wheel_selected.as_ref(), Some(&current.id));
        assert_eq!(self.wheel_scope, Some(WheelScope::App(process)));
        let shown = self.chrome_picker.clone().unwrap();
        assert!(shown.has_layout());
        self.switch_chrome_mode(&shown, ui::Mode::Inherit, cx);
        assert!(self.picker_shown(&shown));
        assert_eq!(shown.count(), 1);
        let preview = shown.slots().unwrap();
        assert!(preview.starts_with(shown.original()));
        assert_choices(&shown, &preview[shown.original().len()..], &[13]);
        drop(self.render_chrome_picker(&shown, 340., cx));
        assert!(self.open_chrome_wheel(&fresh, &requested, cx).is_err());
        assert!(self.picker_shown(&shown));

        // 挑选期间原轮盘有变化，保存必须保留新内容并让用户重新核对。
        self.wheels.wheels[1].slots[0].label = "外部更改".into();
        let changed = self.wheels.clone();
        self.save_chrome_picker(&shown, cx);
        assert_eq!(self.error.as_deref(), Some(CHANGED));
        assert!(self.picker_shown(&shown));
        assert_eq!(self.wheels, changed);
        self.wheels = source.clone();
        self.open_page(Page::Actions, cx);
        assert!(self.chrome_picker.is_none());
        self.save_chrome_picker(&shown, cx);
        assert_eq!(self.wheels, source);

        // 快搜换轮盘时不能顺带保存或抛弃当前格子的名称。
        let edited = (position.ring, position.sector);
        self.open_page(Page::Wheels, cx);
        self.select_wheel_cell(edited, cx);
        assert_eq!(self.wheel_slot_label.read(cx).text_ref(), "自定义名称");
        self.wheel_slot_label
            .update(cx, |input, cx| input.set_text("编辑中", cx));
        assert!(self.open_chrome_wheel(&fresh, &requested, cx).is_err());
        assert_eq!(self.wheel_selected.as_ref(), Some(&current.id));
        assert_eq!(self.wheel_cell, Some(edited));
        assert_eq!(self.wheel_slot_label.read(cx).text_ref(), "编辑中");
        assert!(self.chrome_picker.is_none());
        assert_eq!(self.wheels, source);
        self.select_wheel(current.id.clone(), cx);

        // 新布局只勾选用户点名的两项。关闭后即使保存回调迟到，也不能落盘。
        self.open_chrome_wheel(&fresh, &requested, cx).unwrap();
        assert_eq!(self.wheel_selected.as_ref(), Some(&fresh.id));
        assert!(self.wheel_scope.is_none());
        let opened = self.chrome_picker.clone().unwrap();
        assert!(!opened.has_layout());
        assert_choices(&opened, &opened.slots().unwrap(), &[12, 13]);
        assert_eq!(ui::display_groups(&opened)[0].0, 12);
        drop(self.render_chrome_picker(&opened, 340., cx));
        self.switch_chrome_mode(&opened, ui::Mode::Inherit, cx);
        let inherited = self.chrome_picker.clone().unwrap();
        assert!(inherited.inheriting());
        assert_eq!(inherited.original(), source.wheels[0].slots);
        drop(self.render_chrome_picker(&inherited, 340., cx));
        // 原模式留下的保存事件不可覆盖当前预览。
        self.save_chrome_picker(&opened, cx);
        assert!(self.picker_shown(&inherited));
        assert_eq!(self.wheels, source);
        self.switch_chrome_mode(&inherited, ui::Mode::Separate, cx);
        let independent = self.chrome_picker.clone().unwrap();
        assert!(independent.separate && independent.original().is_empty());
        assert_choices(&independent, &independent.slots().unwrap(), &[12, 13]);
        self.switch_chrome_mode(&independent, ui::Mode::Current, cx);
        let reopened = self.chrome_picker.clone().unwrap();
        assert!(!reopened.inheriting());
        assert_eq!(reopened.slots(), opened.slots());
        let p = reopened.slots().unwrap()[0].position.unwrap();
        self.pick_chrome_cell(&opened, (p.ring, p.sector), cx);
        assert!(self.picker_shown(&reopened));
        self.pick_chrome_cell(&reopened, (p.ring, p.sector), cx);
        let moving = self.chrome_picker.clone().unwrap();
        assert_eq!(moving.moving_cell(), Some((p.ring, p.sector)));
        assert!(moving.proposal(&source, &bindings).is_err());
        drop(self.render_chrome_picker(&moving, 340., cx));
        self.pick_chrome_cell(&moving, (2, 6), cx);
        let placed = self.chrome_picker.clone().unwrap();
        assert!(placed.moving_cell().is_none() && placed.has_positions());
        let pos = placed.slots().unwrap()[0].position.unwrap();
        assert_eq!((pos.ring, pos.sector), (2, 6));
        self.switch_chrome_mode(&placed, ui::Mode::Separate, cx);
        let separate = self.chrome_picker.clone().unwrap();
        assert_eq!(separate.slots(), opened.slots());
        self.switch_chrome_mode(&separate, ui::Mode::Current, cx);
        let current = self.chrome_picker.clone().unwrap();
        assert_eq!(current.slots(), placed.slots());
        self.reset_chrome_positions(&current, cx);
        let reset = self.chrome_picker.clone().unwrap();
        assert_eq!(reset.slots(), opened.slots());
        assert!(self.wheel_cell.is_none());
        assert_eq!(self.wheels, source);
        self.open_page(Page::Actions, cx);
        self.save_chrome_picker(&reset, cx);
        assert!(self.chrome_picker.is_none());
        let favorites = eaclip_request("sqcd dksc sssc xjbj xzlj sdscwz wjcd xzsc").unwrap();
        self.open_chrome_wheel(&fresh, &favorites, cx).unwrap();
        let opened = self.chrome_picker.clone().unwrap();
        assert_eq!(ui::display_groups(&opened)[0].0, 20);
        assert_choices(
            &opened,
            &opened.slots().unwrap(),
            &[11, 12, 20, 21, 22, 23, 24, 25],
        );
        drop(self.render_chrome_picker(&opened, 340., cx));
        self.open_page(Page::Actions, cx);
        assert_eq!(self.wheels, source);
        assert_eq!(Wheels::load(&path).unwrap(), before);
        assert_eq!(self.triggers.bindings(), bindings.as_slice());
        assert_eq!(self.manual_run_count, runs);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));

        self.wheels = before;
        self.page = page;
        self.error = error;
        self.wheel_selected = selected;
        self.wheel_scope = scope;
        self.wheel_cell = cell;
        self.wheel_slot_selected = slot;
        self.wheel_name
            .update(cx, |input, cx| input.set_text(name, cx));
        self.wheel_slot_label
            .update(cx, |input, cx| input.set_text(label, cx));
        self.wheel_copy_target
            .update(cx, |input, cx| input.set_text(copy_target, cx));
        self.wheel_slot_shortcut
            .update(cx, |input, cx| input.set_text(shortcut, cx));
    }
}

fn existing() -> Wheels {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.slots[0].action = ActionSpec::Notification;
    wheel.copy_layout_to_application(None, "code.exe").unwrap();
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let slots = &mut wheel.app_overrides[1].slots;
    position_slots(slots);
    slots[0].label = "改名后".into();
    slots[0].action = chrome_links::LINKS[0].action();
    slots[1].label = "搜索选中".into();
    slots[1].action = ActionSpec::Selection(SelectionAction::SearchOrOpenFile {
        url: "https://example.org/search?q=%s".into(),
    });
    slots[2].label = " 超链接MD ".into();
    slots[3].scene = Some("work".into());
    slots[3].action = chrome_links::BLANK.action();
    wheel.validate().unwrap();
    wheels
}

#[test]
fn home_supplement_requires_a_live_chrome_trigger_outside_the_global_exclusions() {
    use omnitrigger_core::{ExcludedApplications, ProcessScope};
    let mut bindings = crate::settings::defaults();
    bindings.truncate(1);
    bindings[0].enabled = true;
    bindings[0].action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: "test".into(),
    });
    bindings[0].spec.process_scope = ProcessScope::default();
    let none = ExcludedApplications::default();
    let blocked = ExcludedApplications::new(vec!["CHROME".into()]).unwrap();
    assert_eq!(
        history_trigger(&bindings, &none, "test"),
        Some(&bindings[0])
    );
    assert!(history_trigger(&bindings, &none, "other").is_none());
    assert!(history_trigger(&bindings, &blocked, "test").is_none());
    bindings[0].spec.process_scope.allow = vec!["code.exe".into()];
    assert!(history_trigger(&bindings, &none, "test").is_none());
    bindings[0].spec.process_scope.allow = vec!["chrome.exe".into()];
    assert!(history_trigger(&bindings, &none, "test").is_some());
    bindings[0].enabled = false;
    assert!(history_trigger(&bindings, &none, "test").is_none());
}

fn assert_choices(picker: &Picker, slots: &[WheelSlot], indices: &[usize]) {
    assert_eq!(slots.len(), indices.len());
    for (slot, &index) in slots.iter().zip(indices) {
        assert_eq!(slot.label, picker.choices()[index].label);
        assert_eq!(slot.action, picker.choices()[index].action);
        assert_eq!(slot.scene, None);
    }
}

#[test]
fn first_layout_defaults_to_navigation_and_preserves_the_legacy_process_name() {
    let mut wheels = Wheels::default();
    wheels.wheels[0]
        .copy_layout_to_application(None, "chrome")
        .unwrap();
    let mut picker = Picker::new(&wheels.wheels[0], None, "Chrome".into(), false);
    assert!(!picker.has_layout());
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3]);
    picker.toggle(2);
    picker.toggle(7);
    let (mut proposed, id, process) = picker.proposal(&wheels, &[]).unwrap();
    let app = proposed.wheels[0].app_overrides.pop().unwrap();
    assert_eq!(id, wheels.wheels[0].id);
    assert_eq!(process, CHROME);
    assert_eq!(app.process, process);
    assert_choices(&picker, &app.slots, &[0, 1, 3, 7]);
    assert_eq!(proposed, wheels);
}

#[test]
fn common_actions_display_after_navigation_and_keep_the_original_picker_indices() {
    let wheels = Wheels::default();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    let groups = ui::display_groups(&picker);
    let order: Vec<_> = groups
        .iter()
        .flat_map(|(start, items)| *start..*start + items.len())
        .collect();
    assert_eq!(
        order,
        [
            0, 1, 2, 3, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 10, 11, 4, 5, 6, 7,
            8, 9
        ]
    );
    let (start, common) = groups[1];
    assert_eq!(common.len(), 8);
    for (choice, verb) in common.iter().zip([Verb::FileMenu, Verb::ClipToggle]) {
        assert_eq!(
            choice.action,
            ActionSpec::Plugin(PluginActionRef::eaclip(verb))
        );
    }
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3]);
    picker.toggle(start);
    picker.toggle(10);
    picker.set_page_collection(Verb::CollectPage);
    picker.set_search_site(SearchSite::GoogleHk);
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3, 10, 12]);
    picker.separate = true;
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3]);
    picker.toggle(start + 1);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    assert_choices(&picker, &fresh.app_overrides[0].slots, &[0, 1, 2, 3, 13]);
    assert_eq!(proposed, wheels);
    picker.separate = false;
    assert_eq!(
        picker.choices()[10].page_collection(),
        Some(Verb::CollectPage)
    );
    assert_choices(&picker, &picker.slots().unwrap(), &[0, 1, 2, 3, 10, 12]);
}

#[test]
fn original_twenty_and_full_catalog_round_trip_in_preview_positions_and_reject_duplicates() {
    let wheels = Wheels::default();
    for (separate, count) in [(false, 20), (true, 20), (false, 26), (true, 26)] {
        let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
        picker.separate = separate;
        assert_eq!(picker.count(), 4);
        for index in 4..count {
            picker.toggle(index);
        }
        let preview = picker.slots().unwrap();
        assert_choices(&picker, &preview, &(0..count).collect::<Vec<_>>());
        for (slot, choice) in preview.iter().zip(picker.choices()).take(20) {
            let pos = slot.position.unwrap();
            let scale = if count > 20 && choice.ring == 2 { 2 } else { 1 };
            assert_eq!((pos.ring, pos.sector), (choice.ring, choice.sector * scale));
            assert_eq!(pos.sectors, if pos.ring == 0 { 4 } else { 8 * scale });
        }
        let (proposal, id, process) = picker.proposal(&wheels, &[]).unwrap();
        assert_eq!(process, CHROME);
        let scratch = crate::wheels::tests::Scratch::new();
        scratch.save(&proposal).unwrap();
        let saved = Wheels::load(&scratch.bindings()).unwrap();
        assert_eq!(saved, proposal);
        let wheel = saved.wheels.iter().find(|w| w.id == id).unwrap();
        assert_eq!(wheel.slots, wheels.wheels[0].slots);
        assert_eq!(
            wheel.override_for_process(Some(CHROME)).unwrap().slots,
            preview
        );
        assert!(history_additions(wheel).is_empty());
        let mut again = Picker::new(wheel, None, CHROME.into(), false);
        for index in 0..count {
            again.toggle(index);
        }
        assert_eq!(again.count(), 0);
    }
}

#[test]
fn clipboard_actions_respect_scene_slots_and_do_not_replace_a_renamed_menu() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[0].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipboardMenu));
    slots[3].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchClipboard));
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.reminder(&picker.choices()[15]), Some("已有"));
    assert_eq!(picker.reminder(&picker.choices()[16]), Some("场景已有"));
    for index in 12..20 {
        picker.toggle(index);
    }
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[12, 13, 14, 16, 17, 18, 19]);
    assert_eq!(proposed, wheels);
}

#[test]
fn common_actions_leave_same_named_external_slots_and_scene_overrides_in_place() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    for (slot, name) in slots.iter_mut().zip(["文件菜单", "剪贴板"]) {
        slot.label = name.into();
        slot.action = ActionSpec::External(crate::external_action::ExternalAction {
            provider: "原调用".into(),
            command: crate::execution::CommandAction {
                program: r"C:\Synthetic\Legacy.exe".into(),
                args: vec![name.into()],
                working_directory: None,
            },
            disabled_reason: None,
        });
    }
    // 首页跳过同名旧调用。只有编辑器明确勾选后才可并排添加。
    assert!(history_additions(&wheels.wheels[0]).is_empty());
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.count(), 0);
    for index in [12, 13] {
        assert_eq!(picker.reminder(&picker.choices()[index]), Some("同名"));
        picker.toggle(index);
    }
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[12, 13]);
    assert_eq!(proposed, wheels);

    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[2].action = added[0].action.clone();
    slots[3].action = added[1].action.clone();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.reminder(&picker.choices()[12]), Some("已有"));
    assert_eq!(picker.reminder(&picker.choices()[13]), Some("场景已有"));
    picker.toggle(12);
    picker.toggle(13);
    assert_eq!(picker.count(), 1);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[13]);
    assert_eq!(proposed, wheels);
}

#[test]
fn home_skips_renamed_and_scene_actions_and_the_old_history_script() {
    let mut wheel = existing().wheels.remove(0);
    let [menu, clip] = catalog::history_choices();
    let added = history_additions(&wheel);
    assert_eq!(added.len(), 2);
    wheel.app_overrides[1].slots[3].action = clip.action;
    let added = history_additions(&wheel);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].action, menu.action);
    wheel.app_overrides[1].slots[0].action = menu.action;
    assert!(history_additions(&wheel).is_empty());

    wheel.app_overrides[1].slots[3].action = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
        package_id: "examples.n10-rust".into(),
        action_id: "toggle".into(),
        action_version: 1,
        input: serde_json::json!({"profile":"other"}),
    });
    assert!(history_additions(&wheel).is_empty());
    wheel.app_overrides[1].slots[3].action = ActionSpec::Notification;
    for label in [" 剪贴板历史 ", "切换剪贴板历史"] {
        wheel.app_overrides[1].slots[3].label = label.into();
        assert!(history_additions(&wheel).is_empty());
    }
}

#[test]
fn home_requires_an_explicit_chrome_layout_and_room_for_every_missing_action() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.copy_layout_to_application(None, "chrome").unwrap();
    position_slots(&mut wheel.app_overrides[0].slots);
    assert!(history_additions(&wheel).is_empty());
    wheel.copy_layout_to_application(None, CHROME).unwrap();
    assert!(history_additions(&wheel).is_empty());

    // 三圈各两格，最后一个空位放不下两项。
    wheel.app_overrides[1].slots = (0u8..5)
        .map(|i| WheelSlot {
            position: Some(crate::wheels::WheelPosition {
                ring: i / 2,
                sector: i % 2,
                sectors: 2,
                half_step: false,
            }),
            ..wheel.slots[0].clone()
        })
        .collect();
    wheel.validate().unwrap();
    assert!(history_additions(&wheel).is_empty());
    let [menu, clip] = catalog::history_choices();
    wheel.app_overrides[1].slots[0].action = menu.action;
    let added = history_additions(&wheel);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].action, clip.action);
    wheel.app_overrides[1].slots.extend(added);
    wheel.validate().unwrap();
    assert!(history_additions(&wheel).is_empty());
}

#[test]
fn only_an_exact_shared_action_blocks_append() {
    let wheels = existing();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert!(picker.has_layout());
    assert_eq!(picker.count(), 0);
    for (index, note) in [(5, "已有"), (4, "同名"), (6, "近似"), (8, "场景已有")] {
        assert_eq!(picker.reminder(&picker.choices()[index]), Some(note));
        picker.toggle(index);
    }
    assert_eq!(picker.count(), 3);
    let (mut proposed, id, process) = picker.proposal(&wheels, &[]).unwrap();
    assert_eq!(id, wheels.wheels[0].id);
    assert_eq!(process, "Chrome.EXE");
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[4, 6, 8]);
    assert_eq!(proposed, wheels);
}

#[test]
fn search_site_follows_each_target_without_checking_or_repositioning_a_slot() {
    let wheels = existing();
    let mut picker = Rc::new(Picker::new(&wheels.wheels[0], None, CHROME.into(), false));
    let shown = picker.clone();
    Rc::make_mut(&mut picker).set_search_site(SearchSite::GoogleHk);
    assert!(!Rc::ptr_eq(&shown, &picker));
    assert_eq!(shown.choices()[4].search_site(), Some(SearchSite::Google));
    let picker = Rc::make_mut(&mut picker);
    assert_eq!(picker.count(), 0);
    assert_eq!(picker.choices().len(), 26);
    let choice = &picker.choices()[4];
    assert_eq!(choice.search_site(), Some(SearchSite::GoogleHk));
    assert_eq!((choice.ring, choice.sector), (1, 0));
    assert_eq!(picker.reminder(choice), Some("同名"));
    picker.toggle(4);
    picker.separate = true;
    assert_eq!(picker.choices()[4].search_site(), Some(SearchSite::Google));
    assert!(!picker.picks()[4]);
    picker.toggle(4);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    assert_choices(picker, &fresh.app_overrides[0].slots, &[0, 1, 2, 3, 4]);
    assert_eq!(proposed, wheels);
    picker.separate = false;
    assert_eq!(
        picker.choices()[4].search_site(),
        Some(SearchSite::GoogleHk)
    );
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(picker, &added, &[4]);
    assert_eq!(proposed, wheels);
}

#[test]
fn changing_site_unchecks_only_an_exact_non_scene_duplicate() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[0].action = ActionSpec::Selection(SearchSite::Google.action());
    slots[3].action = ActionSpec::Selection(SearchSite::GoogleHk.action());
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    assert_eq!(picker.reminder(&picker.choices()[4]), Some("已有"));
    picker.set_search_site(SearchSite::GoogleHk);
    assert_eq!(picker.reminder(&picker.choices()[4]), Some("场景已有"));
    picker.toggle(4);
    assert_eq!(picker.count(), 1);
    picker.set_search_site(SearchSite::Google);
    assert_eq!(picker.count(), 0);
    assert!(picker.proposal(&wheels, &[]).is_err());
    picker.set_search_site(SearchSite::GoogleHk);
    assert!(!picker.picks()[4]);
    picker.toggle(4);
    picker.toggle(6);
    picker.set_search_site(SearchSite::Google);
    assert_eq!(picker.count(), 1);
    assert!(picker.picks()[6]);
}

#[test]
fn page_link_and_text_draft_are_distinct_and_switch_per_destination() {
    let mut wheels = existing();
    let slots = &mut wheels.wheels[0].app_overrides[1].slots;
    slots[0].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
    slots[3].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SavePageLink));
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    let choice = &picker.choices()[10];
    assert_eq!(choice.page_collection(), Some(Verb::SavePageLink));
    assert_eq!(picker.reminder(choice), Some("场景已有"));
    assert!(!picker.picks()[10]);
    picker.toggle(10);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let added = proposed.wheels[0].app_overrides[1]
        .slots
        .split_off(picker.original().len());
    assert_choices(&picker, &added, &[10]);
    assert_eq!(proposed, wheels);

    picker.set_page_collection(Verb::CollectPage);
    assert_eq!(picker.reminder(&picker.choices()[10]), Some("已有"));
    assert_eq!(picker.count(), 0);
    picker.separate = true;
    assert_eq!(
        picker.choices()[10].page_collection(),
        Some(Verb::SavePageLink)
    );
    picker.set_page_collection(Verb::CollectPage);
    assert!(!picker.picks()[10]);
    picker.toggle(10);
    let (mut proposed, _, _) = picker.proposal(&wheels, &[]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    let draft = &fresh.app_overrides[0].slots[4];
    assert_eq!(draft.label, Verb::CollectPage.wheel_label());
    assert_eq!(
        draft.action,
        ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage))
    );
    assert_eq!(proposed, wheels);
    picker.separate = false;
    assert_eq!(
        picker.choices()[10].page_collection(),
        Some(Verb::CollectPage)
    );
    assert_eq!(picker.count(), 0);
}

#[test]
fn switching_targets_preserves_picks_and_new_wheel_uses_no_source_actions_or_old_binding() {
    let mut wheels = existing();
    let mut other = Wheels::default().wheels.remove(0);
    other.id = "orbit-1".into();
    other.name = "Chrome · 精简".into();
    wheels.wheels.push(other);
    let mut binding = crate::settings::defaults().remove(0);
    binding.enabled = false;
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: "orbit-2".into(),
    });
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    picker.toggle(9);
    picker.separate = true;
    assert_eq!(picker.count(), 4);
    assert_eq!(picker.reminder(&picker.choices()[5]), None);
    for index in [0, 1, 2, 3, 5, 7] {
        picker.toggle(index);
    }
    picker.separate = false;
    assert!(picker.picks()[9]);
    assert_eq!(picker.count(), 1);
    picker.separate = true;
    let (mut proposed, id, process) = picker.proposal(&wheels, &[binding]).unwrap();
    let fresh = proposed.wheels.pop().unwrap();
    assert_eq!(proposed, wheels);
    assert_eq!(id, "orbit-3");
    assert_eq!(fresh.id, id);
    assert_ne!(fresh.name, wheels.wheels[1].name);
    assert_eq!(fresh.slots, Wheels::default().wheels[0].slots);
    assert_eq!(fresh.app_overrides.len(), 1);
    assert_eq!(process, CHROME);
    assert_eq!(fresh.app_overrides[0].process, process);
    assert_choices(&picker, &fresh.app_overrides[0].slots, &[5, 7]);
}

#[test]
fn empty_selection_and_stale_or_missing_source_are_rejected() {
    let mut wheels = existing();
    let mut picker = Picker::new(&wheels.wheels[0], None, CHROME.into(), false);
    picker.toggle(usize::MAX);
    picker.toggle(5);
    assert!(picker.proposal(&wheels, &[]).is_err());
    picker.toggle(6);
    wheels.wheels[0].app_overrides[1].slots[3].scene = None;
    for separate in [false, true] {
        picker.separate = separate;
        assert_eq!(picker.proposal(&wheels, &[]).unwrap_err(), CHANGED);
    }
    wheels.wheels.clear();
    assert_eq!(picker.proposal(&wheels, &[]).unwrap_err(), CHANGED);
}
