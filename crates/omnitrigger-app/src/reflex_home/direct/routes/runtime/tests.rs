use super::*;
use crate::{
    reflex_home::direct::{
        routes::tests::{application_routes, collection_and_extras},
        tests::{clipboard, menu, plugin, slot},
    },
    wheel_workspace::position_slots,
    wheels::{WheelActionRef, Wheels},
    ActionSpec,
};

fn binding(wheel: &WheelDefinition) -> settings::Binding {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    binding
}

fn project(wheel: &WheelDefinition) -> HashMap<WheelSlotKey, WheelSlot> {
    wheel.validate().unwrap();
    wheel_local_actions(wheel, &[binding(wheel)], &ExcludedApplications::default())
}

#[test]
fn six_layouts_map_only_the_22_enabled_original_cells_without_copying() {
    let mut wheel = collection_and_extras();
    let before = wheel.clone();
    let mapped = project(&wheel);
    assert_eq!(mapped.len(), 22);
    assert_eq!(wheel, before);
    for (key, slot) in &mapped {
        assert_eq!(key.wheel_id, wheel.id);
        let process = key.application.as_deref();
        let original = match process {
            None => &wheel.slots,
            Some(_) => &wheel.override_for_process(process).unwrap().slots,
        };
        let source = &original[key.source_index];
        assert!(legacy_id(&source.action).is_some());
        assert_eq!(slot.position, source.position);
        assert!(slot.scene.is_none());
        let verb = match (source.label.as_str(), process) {
            ("设置菜单", _) => {
                assert_eq!(slot.label, "编辑轮盘");
                assert_eq!(slot.action, ActionSpec::EditWheel {});
                continue;
            }
            ("云笔记", _) => Verb::OpenFavorites,
            ("选中收藏", Some("@desktop")) => Verb::SaveSelectedFiles,
            ("选中收藏", _) => Verb::CollectSelection,
            ("网页收藏", Some("chrome.exe")) => Verb::SavePageLink,
            ("网页收藏", Some("@desktop")) => Verb::SaveTypedLink,
            ("网页收藏", _) => Verb::SaveSelectedLink,
            _ => panic!("原格不属于直连白名单"),
        };
        assert_eq!(slot.action, plugin(verb));
        assert_eq!(slot.label, verb.wheel_label());
    }
    wheel.app_overrides[2].process = "Explorer.EXE".into();
    let key = WheelSlotKey::new(&wheel, Some("explorer.exe"), 0);
    assert_eq!(
        project(&wheel)[&key].action,
        plugin(Verb::SaveSelectedFiles)
    );
    let excluded = ExcludedApplications::new(vec!["explorer".into()]).unwrap();
    assert!(wheel_local_actions(&wheel, &[binding(&wheel)], &excluded)
        .keys()
        .all(|k| !matches!(k.application.as_deref(), Some("explorer.exe" | "@desktop"))));
}

#[test]
fn only_a_single_unambiguous_desktop_reopen_can_display_the_list() {
    let mut wheel = application_routes();
    // 内外圈重名，且 Chrome 里还有打开空白页、复制链接等非白名单操作。
    assert!(project(&wheel).is_empty());
    let desktop = &mut wheel.app_overrides[2];
    desktop.slots[5].action = ActionSpec::Notification;
    desktop.slots[5].label = "备用".into();
    let key = WheelSlotKey::new(&wheel, Some("@desktop"), 4);
    let mapped = project(&wheel);
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[&key].action, plugin(Verb::ReopenList));
    assert_eq!(mapped[&key].label, "重开列表");
    let mut trigger = binding(&wheel);
    trigger.spec.process_scope.allow = vec!["chrome.exe".into()];
    assert!(wheel_local_actions(&wheel, &[trigger], &ExcludedApplications::default()).is_empty());
}

#[test]
fn runtime_rejects_other_uses_of_the_same_id_scenes_custom_commands_and_old_packages() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = ["文件菜单", "剪贴板", "书签菜单", "打开网页", "搜索选中"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let mut call = menu();
            call.command.args[0] =
                format!("quicker:runaction:{}", uuid::Uuid::from_u128(i as u128 + 1));
            slot(label, ActionSpec::External(call))
        })
        .collect();
    position_slots(&mut wheel.slots);
    let mapped = project(&wheel);
    assert_eq!(mapped.len(), 3);
    for (index, verb) in [Verb::FileMenu, Verb::ClipToggle, Verb::Bookmarks]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            mapped[&WheelSlotKey::new(&wheel, None, index)].action,
            plugin(verb)
        );
    }
    let mut off = binding(&wheel);
    off.enabled = false;
    assert!(wheel_local_actions(&wheel, &[off], &ExcludedApplications::default()).is_empty());
    wheel.slots[3].action = wheel.slots[0].action.clone();
    wheel.slots[1].action = clipboard(serde_json::json!({"profile":"product"}));
    let mut shadow = wheel.slots[2].clone();
    shadow.scene = Some("work".into());
    shadow.label = "覆盖".into();
    shadow.action = ActionSpec::Notification;
    wheel.slots.push(shadow);
    assert!(project(&wheel).is_empty());
    wheel.slots.pop();
    let ActionSpec::External(call) = &mut wheel.slots[2].action else {
        panic!()
    };
    call.command.args.push("extra".into());
    assert!(project(&wheel).is_empty());
}

#[test]
fn even_layouts_check_the_original_action_and_scope_without_adding_other_routes() {
    let mut wheel = Wheels::default().wheels.remove(0);
    let mut clip = menu();
    clip.command.args[0] = format!("quicker:runaction:{}", uuid::Uuid::from_u128(42));
    let mut unknown = menu();
    unknown.command.args[0] = format!("quicker:runaction:{}", uuid::Uuid::from_u128(43));
    wheel.slots = vec![
        slot("文件菜单", ActionSpec::External(menu())),
        slot("剪贴板", ActionSpec::External(clip)),
        slot("设置菜单", ActionSpec::External(unknown)),
    ];
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    position_slots(&mut wheel.slots);
    let key = |i| WheelSlotKey::new(&wheel, Some("chrome.exe"), i);
    let (file, history, other) = (key(0), key(1), key(2));
    let mapped = project(&wheel);
    assert_eq!(mapped.len(), 5);
    assert_eq!(mapped[&file].action, plugin(Verb::FileMenu));
    assert_eq!(mapped[&history].action, plugin(Verb::ClipToggle));
    assert!(!mapped.contains_key(&other));
    assert_eq!(mapped[&file].position, None);
    assert!(mapped[&WheelSlotKey::new(&wheel, None, 0)]
        .position
        .is_some());
    let excluded = ExcludedApplications::new(vec!["chrome".into()]).unwrap();
    assert!(wheel_local_actions(&wheel, &[binding(&wheel)], &excluded)
        .keys()
        .all(|k| k.application.is_none()));
    let mut disabled = binding(&wheel);
    disabled.enabled = false;
    assert!(wheel_local_actions(&wheel, &[disabled], &ExcludedApplications::default()).is_empty());
    let baseline = wheel.clone();
    let mut extra = menu();
    extra.command.args.push("extra".into());
    let mut uri = menu();
    uri.command.args[0] = format!("{}?x", uri.command.args[0].to_ascii_uppercase());
    for shared in [
        ActionSpec::External(menu()),
        ActionSpec::External(extra),
        ActionSpec::Command(menu().command),
        ActionSpec::External(uri),
    ] {
        wheel.app_overrides[0].slots[2].action = shared;
        let result = project(&wheel);
        assert!(!result.contains_key(&file));
        assert!(!result.contains_key(&WheelSlotKey::new(&wheel, None, 0)));
        assert!(result.contains_key(&history));
    }
    wheel = baseline;
    let slots = &mut wheel.app_overrides[0].slots;
    let ActionSpec::External(call) = &mut slots[1].action else {
        panic!()
    };
    call.command.args.push("extra".into());
    slots[2].action = plugin(Verb::FileMenu);
    assert!(project(&wheel).keys().all(|k| k.application.is_none()));
}

#[test]
fn custom_clipboard_invocations_only_veto_the_shared_id_in_either_slot_order() {
    let mut wheel = Wheels::default().wheels.remove(0);
    let mut command = menu().command;
    command.args[0].push_str("?data");
    command.args.insert(0, "前置参数".into());
    wheel.slots = vec![
        slot("自定义", ActionSpec::Command(command.clone())),
        slot("剪贴板", ActionSpec::External(menu())),
    ];
    assert!(project(&wheel).is_empty());
    wheel.slots.reverse();
    assert!(project(&wheel).is_empty());
    command.program = r"C:\Synthetic Tools\another.exe".into();
    wheel.slots[1].action = ActionSpec::Command(command);
    let result = project(&wheel);
    assert_eq!(result.len(), 1);
    assert_eq!(
        result[&WheelSlotKey::new(&wheel, None, 0)].action,
        plugin(Verb::ClipToggle)
    );
}
