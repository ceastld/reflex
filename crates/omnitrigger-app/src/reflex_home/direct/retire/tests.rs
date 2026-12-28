use super::*;
use crate::{
    reflex_home::direct::tests::{menu, slot},
    settings,
    wheels::{WheelPosition, WheelSlot, Wheels},
};

fn fixture() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = ["云笔记", "文件菜单", "设置菜单", "网页收藏", "保留"]
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let mut call = menu();
            call.command.args[0] = format!(
                "quicker:runaction:{}",
                uuid::Uuid::from_u128(index as u128 + 1)
            );
            let action = if *label == "保留" {
                ActionSpec::Notification
            } else {
                ActionSpec::External(call)
            };
            WheelSlot {
                position: Some(WheelPosition {
                    ring: 1,
                    sector: index as u8,
                    sectors: 16,
                    half_step: true,
                }),
                ..slot(label, action)
            }
        })
        .collect();
    for app in ["chrome.exe", "one.exe", "two.exe", "@desktop", "three.exe"] {
        wheel.copy_layout_to_application(None, app).unwrap();
    }
    wheel.app_overrides[0].slots.remove(0);
    wheel.app_overrides[4].slots.remove(0);
    wheel.validate().unwrap();
    wheel
}

fn draft(source: &WheelDefinition) -> Choice {
    Choice::new(source, Vec::new(), &ExcludedApplications::default()).unwrap()
}

#[test]
fn history_undo_distinguishes_restoring_existing_cells_from_removing_chrome_additions() {
    let wheel = fixture();
    let mut record = Undo {
        source: draft(&wheel).source,
        saved: wheel,
        count: 2,
        replacements: 2,
        history_added: Some(0),
    };
    assert_eq!(record.labels().0, "撤销直连 2 格");
    record.replacements = 1;
    record.history_added = Some(1);
    assert_eq!(record.labels().0, "撤销直连 1 格及 Chrome 新增 1 格");
    assert_eq!(
        record.labels().1,
        "已恢复 1 格的原动作，移除 Chrome 新增的 1 格。"
    );
    record.replacements = 0;
    assert_eq!(record.labels().0, "撤销调整 2 格");
    record.history_added = Some(2);
    assert_eq!(record.labels().0, "撤销直连 · Chrome 新增 2 格");
    assert_eq!(record.labels().1, "已移除 Chrome 新增的 2 格。");
}

#[test]
fn choosing_the_editor_only_changes_checked_settings_cells_and_keeps_their_position() {
    let mut source = fixture();
    let chrome = &mut source.app_overrides[0].slots;
    chrome.retain(|s| s.label != "文件菜单");
    let mut choice = draft(&source);
    assert!(!choice.edit_settings);
    choice.edit_settings = true;
    assert_eq!(choice.count(), 0);
    assert!(choice.preview().is_err());
    let index = choice
        .cells
        .iter()
        .position(|c| c.layout == 1 && c.kind == Kind::Settings)
        .unwrap();
    choice.selected[index] = true;
    assert_eq!(choice.action_label(), "1 格改为编辑轮盘");
    let mut expected = source.clone();
    let target = &mut expected.app_overrides[0].slots[0];
    target.action = ActionSpec::EditWheel {};
    target.label = "编辑轮盘".into();
    assert_eq!(choice.preview().unwrap(), expected);

    // 同格改成文件菜单后不再是旧设置格，不能拿原先的选择覆盖。
    let chrome = &mut source.app_overrides[0].slots;
    chrome[0].action = super::super::direct(crate::eaclip::Verb::FileMenu);
    chrome[0].label = "文件菜单".into();
    assert!(candidates::replace_settings(chrome, 0).is_err());
    assert!(!draft(&source)
        .cells
        .iter()
        .any(|c| c.layout == 1 && c.kind == Kind::Settings));
}

#[test]
fn editor_name_or_action_including_a_scene_blocks_the_batch_only_in_that_layout() {
    for (label, action) in [
        (" 编辑轮盘 ", ActionSpec::Notification),
        ("另一个名称", ActionSpec::EditWheel {}),
    ] {
        let mut source = fixture();
        let other = &mut source.app_overrides[1].slots[4];
        other.label = label.into();
        other.action = action;
        other.scene = Some("work".into());
        source.validate().unwrap();
        let mut choice = draft(&source);
        choice.selected.fill(true);
        choice.edit_settings = true;
        assert!(choice.preview().unwrap_err().contains("已有"));
        assert_eq!(choice.source.wheel, source);
        let blocked = choice
            .cells
            .iter()
            .position(|c| c.layout == 2 && c.kind == Kind::Settings)
            .unwrap();
        choice.selected[blocked] = false;
        assert!(choice.preview().is_ok());
        choice.selected[blocked] = true;
        choice.edit_settings = false;
        assert!(choice.preview().is_ok());
    }
}

#[test]
fn removing_selected_ordinary_slots_retains_unselected_actions_and_chrome_page_link() {
    let source = fixture();
    let mut plan = draft(&source);
    assert_eq!(plan.count(), 0);
    assert!(plan.preview().is_err());
    assert_eq!(plan.cells.len(), 15);
    for (cell, flag) in plan.cells.iter().zip(&mut plan.selected) {
        *flag = cell.kind == Kind::Page || (cell.kind == Kind::Settings && cell.layout != 1);
    }
    assert_eq!(plan.count(), 10);
    let mut expected = source.clone();
    let keep = |s: &WheelSlot| !matches!(s.label.as_str(), "设置菜单" | "网页收藏");
    expected.slots.retain(keep);
    for app in &mut expected.app_overrides[1..] {
        app.slots.retain(keep);
    }
    assert_eq!(plan.preview().unwrap(), expected);
    assert_eq!(plan.source.wheel.slots[0].label, "云笔记");
    plan.note_target = NoteTarget::Clear;
    plan.selected.fill(true);
    let after = plan.preview().unwrap();
    assert_eq!(after.app_overrides[0].slots[1].label, "网页收藏");
    assert_eq!(
        after.slots,
        [source.slots[1].clone(), source.slots[4].clone()]
    );
    assert_eq!(source, plan.source.wheel);
}

#[test]
fn mixed_changes_replace_four_notes_and_leave_chrome_and_kept_positions_intact() {
    let source = fixture();
    for target in [NoteTarget::New, NoteTarget::Open, NoteTarget::Search] {
        let mut plan = draft(&source);
        assert_eq!(plan.note_target, NoteTarget::New);
        plan.note_target = target;
        assert_eq!(plan.note_count(), 0);
        for (cell, on) in plan.cells.iter().zip(&mut plan.selected) {
            *on = cell.kind == Kind::Note;
        }
        assert_eq!(plan.action_label(), format!("4 格改用{}", target.label()));
        let mut expected = source.clone();
        for slots in std::iter::once(&mut expected.slots)
            .chain(expected.app_overrides.iter_mut().map(|app| &mut app.slots))
        {
            for slot in slots.iter_mut().filter(|s| s.label == "云笔记") {
                slot.action = super::super::direct(target.verb().unwrap());
                slot.label = target.label().into();
            }
        }
        assert_eq!(plan.preview().unwrap(), expected);
        plan.selected.fill(true);
        assert_eq!(plan.note_count(), 4);
        assert_eq!(
            plan.action_label(),
            format!("清空 11 格，4 格改用{}", target.label())
        );
        let saved = plan.preview().unwrap();
        assert_eq!(saved.slots[0], expected.slots[0]);
        assert_eq!(saved.slots[1], source.slots[1]);
        assert_eq!(saved.slots[2], source.slots[4]);
        assert_eq!(saved.app_overrides[0].slots[1].label, "网页收藏");
        assert!(candidates::scan(&saved).is_empty());
    }
}

#[test]
fn overlapping_target_vetoes_the_whole_mixed_request_and_clear_stays_explicit() {
    let mut source = fixture();
    source.app_overrides[2].slots[1].label = "搜索收藏".into();
    let mut plan = draft(&source);
    plan.selected.fill(true);
    plan.note_target = NoteTarget::Search;
    assert!(plan.preview().unwrap_err().contains("已有"));
    assert_eq!(plan.source.wheel, source);
    plan.note_target = NoteTarget::Clear;
    assert_eq!(plan.action_label(), "清空 15 格");
    assert!(plan.preview().is_ok());
}

#[test]
fn rejecting_last_ordinary_action_keeps_the_whole_plan_unchanged() {
    let mut source = fixture();
    source.app_overrides[3]
        .slots
        .retain(|s| s.label == "设置菜单");
    let mut plan = draft(&source);
    plan.selected.fill(true);
    assert!(plan.preview().unwrap_err().contains("普通格"));
    assert_eq!(plan.source.wheel, source);
    plan.edit_settings = true;
    assert_eq!(plan.preview().unwrap().app_overrides[3].slots.len(), 1);
}

impl Workspace {
    pub(in crate::reflex_home::direct) fn check_retirement_saves(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        let original = std::fs::read(&path).unwrap();
        let previous_page = self.page;
        self.page = crate::Page::Home;
        let mut initial = self.wheels.clone();
        initial.wheels[0] = fixture();
        initial
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(initial.clone(), cx);
        let previous_cell = self.wheel_cell.take();
        let choice = Rc::new(self.retirement_choice(&initial.wheels[0]).unwrap());
        self.open_retirement(choice.clone(), cx);
        assert!(self.save_retirement(&choice, cx).is_err());
        assert_eq!(choice.count(), 0);
        drop(self.retirement_review(&choice, cx));
        let index = choice
            .cells
            .iter()
            .position(|cell| cell.kind == Kind::Settings && cell.layout == 0)
            .unwrap();
        self.toggle_retirement(&choice, index, cx);
        let Some(Review::Retire(picked)) = &self.home.wheel_batch else {
            panic!("未打开清理核对页")
        };
        let picked = picked.clone();
        assert_eq!(picked.count(), 1);
        self.toggle_retirement(&choice, index, cx);
        assert!(self.save_retirement(&choice, cx).is_err());
        self.close_retirement(&picked, cx);
        assert!(self.save_retirement(&picked, cx).is_err());
        assert!(self.home.wheel_undo.is_none());
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        self.open_retirement(picked.clone(), cx);
        let previous_scope = self.wheel_scope.take();
        let previous_selection = self.wheel_selected.replace(initial.wheels[0].id.clone());
        self.wheel_cell = Some((1, 2));
        assert_eq!(self.save_retirement(&picked, cx).unwrap_err(), EDITING);
        self.wheel_cell = None;
        self.test_data = true;
        assert!(self.save_retirement(&picked, cx).is_err());
        self.test_data = false;
        self.save_retirement(&picked, cx).unwrap();
        assert!(self.save_retirement(&picked, cx).is_err());
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(saved.wheels[0], picked.preview().unwrap());
        assert_eq!(saved, self.wheels);
        let undo = self.home.wheel_undo.clone().unwrap();
        assert_eq!(undo.labels().0, "撤销清空 1 格");
        self.reload_home(cx);
        assert!(self.undo_retirement_entry(cx).is_some());
        let mut concurrent = saved.clone();
        concurrent.wheels[0].slots[1].label = "其他窗口改动".into();
        concurrent
            .save_changes(&path, &saved, &self.wheel_scenes)
            .unwrap();
        assert!(self.undo_retirement(&undo, cx).is_err());
        assert_eq!(Wheels::load(&path).unwrap(), concurrent);
        assert!(self.home.wheel_undo.is_some());
        saved
            .save_changes(&path, &concurrent, &self.wheel_scenes)
            .unwrap();
        self.wheel_cell = Some((1, 2));
        assert_eq!(self.undo_retirement(&undo, cx).unwrap_err(), EDITING);
        self.wheel_cell = None;
        self.undo_retirement(&undo, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        assert!(self.undo_retirement(&undo, cx).is_err());
        assert!(self.home.wheel_undo.is_none());
        self.open_retirement(picked.clone(), cx);
        self.set_edit_settings(&picked, true, cx);
        let Some(Review::Retire(local)) = &self.home.wheel_batch else {
            panic!("清理核对页丢失")
        };
        let local = local.clone();
        self.set_edit_settings(&picked, false, cx);
        assert!(self.save_retirement(&picked, cx).is_err());
        assert!(local.edit_settings);
        self.eaclip_changing = true;
        self.save_retirement(&local, cx).unwrap();
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(saved.wheels[0], local.preview().unwrap());
        assert_eq!(saved.wheels[0].slots[2].action, ActionSpec::EditWheel {});
        let local_undo = self.home.wheel_undo.clone().unwrap();
        assert_eq!(local_undo.labels().0, "撤销调整 1 格");
        self.undo_retirement(&local_undo, cx).unwrap();
        self.eaclip_changing = false;
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        let mut mixed = self.retirement_choice(&initial.wheels[0]).unwrap();
        mixed.selected.fill(true);
        mixed.edit_settings = true;
        let first = Rc::new(mixed);
        self.open_retirement(first.clone(), cx);
        self.set_note_target(&first, NoteTarget::Open, cx);
        assert!(self.save_retirement(&first, cx).is_err());
        let Some(Review::Retire(current)) = &self.home.wheel_batch else {
            panic!("核对页丢失")
        };
        let current = current.clone();
        self.set_note_target(&first, NoteTarget::Clear, cx);
        assert!(self.reviewing_retirement(&current));
        assert_eq!(current.note_target, NoteTarget::Open);
        assert_eq!(current.note_count(), 4);
        assert_eq!(
            current.action_label(),
            "清空 5 格，4 格改用打开收藏，6 格改为编辑轮盘"
        );
        drop(self.retirement_review(&current, cx));
        self.eaclip_changing = true;
        assert!(self
            .save_retirement(&current, cx)
            .unwrap_err()
            .contains("EaClip"));
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        self.eaclip_changing = false;
        self.save_retirement(&current, cx).unwrap();
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(saved.wheels[0], current.preview().unwrap());
        assert_eq!(saved.wheels[0].slots[0].label, "打开收藏");
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        let latest = self.home.wheel_undo.clone().unwrap();
        assert_eq!((latest.replacements, latest.count), (10, 15));
        assert_eq!(latest.labels().0, "撤销调整 15 格");
        assert!(self.undo_retirement(&undo, cx).is_err());
        self.eaclip_changing = true;
        self.undo_retirement(&latest, cx).unwrap();
        self.eaclip_changing = false;
        assert_eq!(Wheels::load(&path).unwrap(), initial);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        self.wheel_selected = previous_selection;
        self.wheel_scope = previous_scope;
        self.wheel_cell = previous_cell;
        self.page = previous_page;
    }
}
