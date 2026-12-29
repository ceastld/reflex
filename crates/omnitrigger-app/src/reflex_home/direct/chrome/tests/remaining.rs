use super::*;

fn remaining() -> WheelDefinition {
    // 四个网页操作、选区搜索和两个补位已经保存，剩下设置菜单和两种收藏。
    let mut draft = choice(&fixture());
    for (on, item) in draft.selected.iter_mut().zip(draft.items.iter()) {
        *on = matches!(item.group, Group::Browser | Group::Search);
    }
    let mut wheel = draft.preview().wheel;
    let chrome = &wheel.app_overrides[1].slots;
    assert_eq!(chrome.len(), 28);
    assert_eq!(chrome[26].action, direct(Verb::FileMenu));
    assert_eq!(chrome[27].action, direct(Verb::ClipToggle));
    // 其他布局中的相同旧调用不得一起替换。
    wheel.slots = chrome
        .iter()
        .filter(|slot| legacy_id(&slot.action).is_some())
        .cloned()
        .collect();
    assert_eq!(wheel.slots.len(), 3);
    wheel.app_overrides[0].slots.clone_from(&wheel.slots);
    wheel.validate().unwrap();
    wheel
}

fn expected(source: &WheelDefinition, edit: bool) -> WheelDefinition {
    let mut wheel = source.clone();
    for slot in &mut wheel.app_overrides[1].slots {
        let (label, action) = match slot.label.as_str() {
            "设置菜单" if edit => ("编辑轮盘", ActionSpec::EditWheel {}),
            "网页收藏" => (Verb::SavePageLink.wheel_label(), direct(Verb::SavePageLink)),
            "选中收藏" => (Verb::CollectCopy.wheel_label(), direct(Verb::CollectCopy)),
            _ => continue,
        };
        slot.label = label.into();
        slot.action = action;
    }
    wheel
}

#[test]
fn existing_file_menu_keeps_its_slot_and_allows_edit_only_by_choice() {
    let source = remaining();
    let mut draft = choice(&source);
    assert_eq!(draft.items.len(), 3);
    assert!(!draft.add_history);
    for (item, &on) in draft.items.iter().zip(&draft.selected) {
        assert!(matches!(
            item.group,
            Group::Page | Group::Copy | Group::EditWheel
        ));
        assert_eq!(on, item.group == Group::Page);
    }
    draft.selected.fill(true);
    let preview = draft.preview();
    assert_eq!(
        (preview.replacements, preview.added, preview.remaining),
        (3, 0, 0)
    );
    draft.check(&preview, |_| None).unwrap();
    assert_eq!(preview.wheel, expected(&source, true));
    assert!(Choice::new(&preview.wheel, &settings::defaults()[0], |_| true).is_none());
}

#[test]
fn previously_migrated_plugin_slots_keep_their_old_labels() {
    let mut source = expected(&remaining(), false);
    for slot in &mut source.app_overrides[1].slots {
        if slot.action == direct(Verb::SavePageLink) {
            slot.label = "网页收藏".into();
        } else if slot.action == direct(Verb::CollectCopy) {
            slot.label = "选中收藏".into();
        }
    }
    let mut draft = choice(&source);
    assert_eq!(draft.items.len(), 1);
    assert_eq!(draft.items[0].group, Group::EditWheel);
    draft.selected[0] = true;
    let settings = &mut source.app_overrides[1].slots[draft.items[0].index];
    settings.action = ActionSpec::EditWheel {};
    settings.label = "编辑轮盘".into();
    assert_eq!(draft.preview().wheel, source);
}

impl Workspace {
    pub(super) fn check_remaining_chrome(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let mut initial = self.wheels.clone();
        initial.wheels[0] = remaining();
        initial
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(initial.clone(), cx);
        for edit in [false, true] {
            self.browser_connector_ui.simulate_installed(!edit);
            let previous = self.plugin_settings_error.take();
            if edit {
                self.plugin_settings_error = Some("EaClip 不可用".into());
            }
            let before = self.wheels.clone();
            let shown = Rc::new(self.chrome_choice(&before.wheels[0]).unwrap());
            self.open_chrome_review(shown.clone(), cx);
            drop(self.chrome_review(&shown, cx));
            if edit {
                assert_eq!(shown.items.len(), 1);
                assert_eq!(shown.items[0].group, Group::EditWheel);
                assert_eq!(shown.selected, [false]);
                assert!(self.save_chrome_review(&shown, cx).is_err());
            }
            self.edit_chrome_review(
                &shown,
                |draft| {
                    for (on, item) in draft.selected.iter_mut().zip(draft.items.iter()) {
                        *on = if edit {
                            item.group == Group::EditWheel
                        } else {
                            matches!(item.group, Group::Page | Group::Copy)
                        };
                    }
                },
                cx,
            );
            let Some(Review::Chrome(current)) = &self.home.wheel_batch else {
                panic!("应保留 Chrome 核对页");
            };
            let current = current.clone();
            drop(self.chrome_review(&current, cx));
            assert_eq!(Wheels::load(&path).unwrap(), before);
            self.save_chrome_review(&current, cx).unwrap();
            self.plugin_settings_error = previous;
            let mut wanted = initial.clone();
            wanted.wheels[0] = expected(&initial.wheels[0], edit);
            assert_eq!(Wheels::load(&path).unwrap(), wanted);
            assert_eq!(self.wheels, wanted);
            if edit {
                assert!(self.chrome_choice(&wanted.wheels[0]).is_none());
                let undo = self.home.wheel_undo.clone().unwrap();
                self.undo_retirement(&undo, cx).unwrap();
                assert_eq!(Wheels::load(&path).unwrap(), before);
            }
        }
    }
}
