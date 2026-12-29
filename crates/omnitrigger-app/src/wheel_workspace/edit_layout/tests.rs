use super::*;
use crate::wheel_scenes::TargetContext;
use omnitrigger_core::WindowRole;

fn fixture() -> (Wheels, CompiledScenes) {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.slots[1].label = "编辑轮盘".into();
    wheel.slots[1].action = ActionSpec::EditWheel {};
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let slots = &mut wheel.app_overrides[0].slots;
    position_slots(slots);
    // 同标签、同动作、同方位。命中的场景格位于原下标 4，显示下标 3。
    slots.push(WheelSlot {
        scene: Some("web".into()),
        ..slots[1].clone()
    });
    let scenes = crate::scenes::compile(
        &serde_json::from_value(serde_json::json!({
            "web": {"process_scope": {"allow": ["chrome"]}}
        }))
        .unwrap(),
        &crate::app_sets::AppSets::new(),
    )
    .unwrap();
    crate::wheel_scenes::check_wheel(wheel, &scenes).unwrap();
    (wheels, scenes)
}

fn launch(
    wheels: &Wheels,
    scenes: &CompiledScenes,
    ids: &mut HashMap<WheelSlotKey, u64>,
) -> (u64, String, WheelSlot) {
    let mut triggers =
        crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
    let active = ActiveWheel::for_target(
        &wheels.wheels[0],
        scenes,
        Some("chrome.exe"),
        TargetContext {
            process: Some("chrome.exe"),
            role: WindowRole::Application,
        },
        ids,
        &mut triggers,
    )
    .unwrap();
    active.selection(3).unwrap()
}

#[test]
fn editor_uses_the_original_source_and_rejects_missing_ambiguous_or_stale_ids() {
    let (mut wheels, scenes) = fixture();
    let mut ids = HashMap::new();
    let (id, name, entry) = launch(&wheels, &scenes, &mut ids);
    let target = destination(&wheels, &scenes, &ids, id, &name, &entry, None).unwrap();
    assert_eq!(
        target.scope,
        Some(WheelScope::AppScene {
            process: "Chrome.EXE".into(),
            name: "web".into()
        })
    );
    assert_eq!(target.cell, (0, 1));
    assert!(destination(&wheels, &scenes, &ids, u64::MAX, &name, &entry, None).is_none());
    assert!(destination(
        &wheels,
        &CompiledScenes::default(),
        &ids,
        id,
        &name,
        &entry,
        None
    )
    .is_none());
    let shared = WheelSlotKey::new(&wheels.wheels[0], None, 1);
    ids.insert(shared.clone(), id);
    assert!(destination(&wheels, &scenes, &ids, id, &name, &entry, None).is_none());
    ids.insert(shared, 99);
    let ordinary = &wheels.wheels[0].slots[1];
    let target = destination(&wheels, &scenes, &ids, 99, &name, ordinary, None).unwrap();
    assert_eq!((target.scope, target.cell), (None, (0, 1)));
    wheels.wheels[0].app_overrides[0].slots[4].action = ActionSpec::Notification;
    assert!(destination(&wheels, &scenes, &ids, id, &name, &entry, None).is_none());
}

#[test]
fn projected_settings_rechecks_the_exact_original_and_current_route_before_editing() {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    position_slots(&mut wheel.slots);
    wheel.slots[1].label = "设置菜单".into();
    wheel.slots[1].action = ActionSpec::External(crate::external_action::ExternalAction {
        provider: "Quicker".into(),
        command: crate::execution::CommandAction {
            program: r"C:\Synthetic\QuickerStarter.exe".into(),
            args: vec!["quicker:runaction:12345678-1234-4abc-8def-0123456789ab".into()],
            working_directory: None,
        },
        disabled_reason: None,
    });
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let mut binding = crate::settings::defaults().remove(0);
    binding.enabled = true;
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    let bindings = [binding];
    let excluded = omnitrigger_core::ExcludedApplications::default();
    let key = WheelSlotKey::new(wheel, Some("Chrome.EXE"), 1);
    let original = (key.clone(), wheel.app_overrides[0].slots[1].clone());
    let actions = crate::reflex_home::routes::wheel_local_actions(wheel, &bindings, &excluded);
    let entry = &actions[&key];
    assert_eq!(entry.action, ActionSpec::EditWheel {});
    assert_ne!(entry.label, original.1.label);
    let shared = WheelSlotKey::new(wheel, None, 1);
    assert_eq!(actions.get(&shared), Some(entry));
    let ids = HashMap::from([(shared, 6), (key, 7)]);
    let local = LocalEdit {
        original: &original,
        bindings: &bindings,
        excluded: &excluded,
    };
    let scenes = CompiledScenes::default();
    let name = &wheels.wheels[0].name;
    let locate = |id, name: &str, entry: &WheelSlot, projection: Option<LocalEdit<'_>>| {
        destination(&wheels, &scenes, &ids, id, name, entry, projection)
    };
    let target = locate(7, name, entry, Some(local)).unwrap();
    assert_eq!(target.scope, Some(WheelScope::App("Chrome.EXE".into())));
    assert_eq!(target.cell, (0, 1));
    assert!(locate(6, name, entry, Some(local)).is_none());
    assert!(locate(7, name, entry, None).is_none());
    assert!(locate(7, name, &original.1, Some(local)).is_none());
    assert!(locate(7, &format!("试用 · {name}"), entry, Some(local)).is_none());

    let mut changed = original.clone();
    let ActionSpec::External(external) = &mut changed.1.action else {
        unreachable!()
    };
    external.command.args[0] = "quicker:runaction:22345678-1234-4abc-8def-0123456789ab".into();
    let stale = LocalEdit {
        original: &changed,
        ..local
    };
    assert!(locate(7, name, entry, Some(stale)).is_none());
    let mut forged = entry.clone();
    forged.position = wheels.wheels[0].slots[0].position;
    assert!(locate(7, name, &forged, Some(local)).is_none());
    forged = entry.clone();
    forged.label = "设置菜单".into();
    assert!(locate(7, name, &forged, Some(local)).is_none());
    let mut disabled = bindings.clone();
    disabled[0].enabled = false;
    let unbound = LocalEdit {
        bindings: &disabled,
        ..local
    };
    assert!(locate(7, name, entry, Some(unbound)).is_none());
    let excluded = omnitrigger_core::ExcludedApplications::new(vec!["chrome".into()]).unwrap();
    let blocked = LocalEdit {
        excluded: &excluded,
        ..local
    };
    assert!(locate(7, name, entry, Some(blocked)).is_none());

    // 即使调用方伪造了一致的快照，也不能从场景格或停用格投影。
    for scene in [false, true] {
        let mut blocked = wheels.clone();
        let source = &mut blocked.wheels[0].app_overrides[0].slots[1];
        if scene {
            source.scene = Some("web".into());
        } else if let ActionSpec::External(external) = &mut source.action {
            external.disabled_reason = Some("停用".into());
        }
        let rejected = (original.0.clone(), source.clone());
        let fake = LocalEdit {
            original: &rejected,
            ..local
        };
        assert!(destination(&blocked, &scenes, &ids, 7, name, entry, Some(fake)).is_none());
    }
}

impl Workspace {
    /// 在隔离窗口中从已保存的轮盘解析实际入口，确认同名格不会跳到另一个布局。
    pub(crate) fn check_migrated_layouts(&mut self, cx: &mut Context<Self>) {
        let saved = self.wheels.clone();
        let wheel = &saved.wheels[0];
        let path = crate::settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        assert_eq!(wheel.app_overrides.len(), 5);
        let mut seen = std::collections::HashSet::new();
        let layouts = std::iter::once(None).chain(
            wheel
                .app_overrides
                .iter()
                .map(|app| Some(app.process.as_str())),
        );
        for layout in layouts {
            let key = layout.unwrap_or("other.exe").to_lowercase();
            let (image, role) = if key == "@desktop" {
                ("explorer.exe", WindowRole::Desktop)
            } else {
                (key.as_str(), WindowRole::Application)
            };
            let active = ActiveWheel::for_target(
                wheel,
                &self.wheel_scenes,
                Some(&key),
                TargetContext {
                    process: Some(image),
                    role,
                },
                &mut self.wheel_runtime_ids,
                &mut self.triggers,
            )
            .unwrap();
            let index = active
                .definition
                .slots
                .iter()
                .position(|s| s.action == ActionSpec::EditWheel {})
                .unwrap();
            let (id, name, entry) = active.selection(index).unwrap();
            let position = entry.position.unwrap();
            assert!(seen.insert(id));
            self.locate_invoking_layout(id, &name, &entry, None, cx)
                .unwrap();
            assert_eq!(self.page, Page::Wheels);
            assert_eq!(self.wheel_scope, layout.map(|s| WheelScope::App(s.into())));
            assert_eq!(self.wheel_cell, Some((position.ring, position.sector)));
            assert_eq!(self.selected_wheel_runtime_id(), Some(id));
            assert_eq!(self.wheel_slot_label.read(cx).text_ref(), "编辑轮盘");
        }
        self.select_wheel(wheel.id.clone(), cx);
        self.open_page(Page::Home, cx);
        assert_eq!(self.wheels, saved);
        assert_eq!(Wheels::load(&path).unwrap(), saved);
    }

    /// 仅由使用临时配置的隔离 GPUI 窗口调用，不激活窗口或派发动作。
    pub(crate) fn check_edit_layout(&mut self, cx: &mut Context<Self>) {
        let (wheels, scenes) = fixture();
        let mut ids = HashMap::new();
        let (id, name, entry) = launch(&wheels, &scenes, &mut ids);
        let original = std::mem::replace(&mut self.wheels, wheels.clone());
        let original_scenes = std::mem::replace(&mut self.wheel_scenes, scenes);
        let original_ids = std::mem::replace(&mut self.wheel_runtime_ids, ids);
        let selected = self.wheel_selected.clone();
        let page = self.page;
        let wheel_id = wheels.wheels[0].id.clone();
        self.select_wheel(wheel_id.clone(), cx);
        self.page = Page::Actions;
        self.select_wheel_cell((0, 0), cx);
        self.wheel_slot_label
            .update(cx, |input, cx| input.set_text("未保存", cx));
        assert!(self
            .locate_invoking_layout(id, &name, &entry, None, cx)
            .is_err());
        assert_eq!(self.page, Page::Actions);
        assert_eq!(self.wheel_slot_label.read(cx).text_ref(), "未保存");
        assert_eq!(self.wheel_cell, Some((0, 0)));
        self.select_wheel(wheel_id.clone(), cx);
        self.select_wheel_cell((1, 0), cx);
        self.wheel_slot_shortcut
            .update(cx, |input, cx| input.set_text("Ctrl+T", cx));
        assert!(self
            .locate_invoking_layout(id, &name, &entry, None, cx)
            .is_err());
        assert_eq!(self.wheel_slot_shortcut.read(cx).text_ref(), "Ctrl+T");
        self.select_wheel(wheel_id, cx);
        self.locate_invoking_layout(id, &name, &entry, None, cx)
            .unwrap();
        assert_eq!(self.page, Page::Wheels);
        assert_eq!(self.wheel_cell, Some((0, 1)));
        assert_eq!(self.selected_wheel_runtime_id(), Some(id));
        assert_eq!(self.wheels, wheels);

        self.wheels = original;
        self.wheel_scenes = original_scenes;
        self.wheel_runtime_ids = original_ids;
        self.check_saved_wheel_name(cx);
        if let Some(selected) = selected {
            self.select_wheel(selected, cx);
        }
        self.page = page;
    }

    fn check_saved_wheel_name(&mut self, cx: &mut Context<Self>) {
        let path = crate::settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        self.select_wheel(self.wheels.wheels[0].id.clone(), cx);
        let name = self.wheels.wheels[0].name.clone();
        self.wheel_name
            .update(cx, |input, cx| input.set_text("  ", cx));
        self.save_wheel_name(cx);
        assert!(self.error.is_some());
        assert_eq!(self.wheel_name.read(cx).text_ref(), "  ");
        assert!(self.has_wheel_draft(cx));

        self.wheel_name
            .update(cx, |input, cx| input.set_text(format!(" {name} "), cx));
        assert!(self.has_wheel_draft(cx));
        self.save_wheel_name(cx);
        assert!(self.error.is_none(), "{:?}", self.error);
        assert_eq!(self.wheel_name.read(cx).text_ref(), name);
        assert_eq!(Wheels::load(&path).unwrap(), self.wheels);
        assert!(!self.has_wheel_draft(cx));
    }
}
