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
    let target = destination(&wheels, &scenes, &ids, id, &name, &entry).unwrap();
    assert_eq!(
        target.scope,
        Some(WheelScope::AppScene {
            process: "Chrome.EXE".into(),
            name: "web".into()
        })
    );
    assert_eq!(target.cell, (0, 1));
    assert!(destination(&wheels, &scenes, &ids, u64::MAX, &name, &entry).is_none());
    assert!(destination(&wheels, &CompiledScenes::default(), &ids, id, &name, &entry).is_none());
    let shared = WheelSlotKey::new(&wheels.wheels[0], None, 1);
    ids.insert(shared.clone(), id);
    assert!(destination(&wheels, &scenes, &ids, id, &name, &entry).is_none());
    ids.insert(shared, 99);
    let ordinary = &wheels.wheels[0].slots[1];
    let target = destination(&wheels, &scenes, &ids, 99, &name, ordinary).unwrap();
    assert_eq!((target.scope, target.cell), (None, (0, 1)));
    wheels.wheels[0].app_overrides[0].slots[4].action = ActionSpec::Notification;
    assert!(destination(&wheels, &scenes, &ids, id, &name, &entry).is_none());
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
            self.locate_invoking_layout(id, &name, &entry, cx).unwrap();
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
        assert!(self.locate_invoking_layout(id, &name, &entry, cx).is_err());
        assert_eq!(self.page, Page::Actions);
        assert_eq!(self.wheel_slot_label.read(cx).text_ref(), "未保存");
        assert_eq!(self.wheel_cell, Some((0, 0)));
        self.select_wheel(wheel_id.clone(), cx);
        self.select_wheel_cell((1, 0), cx);
        self.wheel_slot_shortcut
            .update(cx, |input, cx| input.set_text("Ctrl+T", cx));
        assert!(self.locate_invoking_layout(id, &name, &entry, cx).is_err());
        assert_eq!(self.wheel_slot_shortcut.read(cx).text_ref(), "Ctrl+T");
        self.select_wheel(wheel_id, cx);
        self.locate_invoking_layout(id, &name, &entry, cx).unwrap();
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
