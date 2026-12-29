use super::*;
use crate::{
    reflex_home::direct::tests::{clipboard, menu, plugin, slot, wheel},
    wheel_workspace::position_slots,
    wheels::{WheelActionRef, Wheels},
};

mod batches;
mod cleanup;
mod collections;
mod extras;
mod local;
mod text;

fn source() -> WheelDefinition {
    let mut source = wheel(&clipboard(json!({"dataRoot":"PRIVATE"})));
    position_slots(&mut source.slots);
    source
}

fn trigger(source: &WheelDefinition) -> [settings::Binding; 1] {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: source.id.clone(),
    });
    binding.spec.process_scope = Default::default();
    binding.spec.pointer_scope.allow = vec!["reader.exe".into()];
    [binding]
}

#[test]
fn only_requested_layout_changes_and_review_follows_catalog_order() {
    let mut source = source();
    for process in ["Chrome.EXE", "@desktop"] {
        source.copy_layout_to_application(None, process).unwrap();
    }
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 6);
    assert_eq!(
        routes[0],
        json!({"wheel_route":{
            "wheel":source.id, "process":null, "operation":"replace",
            "action":"clip-toggle", "position":source.slots[0].position
        }})
    );
    assert!(!json!(routes).to_string().contains("PRIVATE"));
    assert_eq!(routes[2]["wheel_route"]["process"], "Chrome.EXE");
    let change = plan(&source, &bindings, &none, &routes[2..3]).unwrap();
    let mut expected = source.clone();
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    assert_eq!(change.before, source);
    assert_eq!(change.after, expected);
    assert_eq!(
        change.rows,
        [Row {
            process: Some("Chrome.EXE".into()),
            label: "剪贴板".into(),
            position: source.slots[0].position.unwrap(),
            added: false,
            route: Route::EaClip(Verb::ClipToggle),
        }]
    );

    let reversed = [routes[5].clone(), routes[0].clone()];
    let both = plan(&source, &bindings, &none, &reversed).unwrap();
    assert_eq!(both.rows[0].process, None);
    assert_eq!(both.rows[1].process.as_deref(), Some("@desktop"));
    assert_eq!(both.rows[1].route, Route::EaClip(Verb::FileMenu));
    let blocked = ExcludedApplications::new(vec!["chrome".into(), "EXPLORER.EXE".into()]).unwrap();
    assert_eq!(list(&source, &bindings, &blocked), routes[..2]);
    assert!(plan(&source, &bindings, &blocked, &reversed).is_err());
}

fn legacy(label: &str, id: u8) -> WheelSlot {
    let mut entry = menu();
    entry.command.args[0] = format!("quicker:runaction:12345678-1234-4abc-8def-0123456789{id:02x}");
    slot(label, ActionSpec::External(entry))
}

#[test]
fn quicker_clipboard_routes_use_exact_positions_and_refuse_ambiguous_or_stale_calls() {
    let mut source = source();
    source.slots[0].action = legacy("剪贴板", 7).action;
    source
        .copy_layout_to_application(None, "Editor.EXE")
        .unwrap();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let entries = list(&source, &bindings, &none);
    assert_eq!(entries.len(), 4);
    let change = plan(&source, &bindings, &none, &entries[2..3]).unwrap();
    let mut expected = source.clone();
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    assert_eq!(change.after, expected);
    assert_eq!(change.rows[0].label, "剪贴板");
    assert_eq!(change.rows[0].process.as_deref(), Some("Editor.EXE"));
    let blocked = ExcludedApplications::new(vec!["editor".into()]).unwrap();
    assert_eq!(list(&source, &bindings, &blocked), entries[..2]);
    assert!(plan(&source, &bindings, &blocked, &entries[2..3]).is_err());
    let mut hidden = slot("其他名称", plugin(Verb::ClipToggle));
    hidden.scene = Some("work".into());
    hidden.position = source.slots[1].position;
    source.app_overrides[0].slots.push(hidden);
    assert!(!list(&source, &bindings, &none).contains(&entries[2]));
    assert!(plan(&source, &bindings, &none, &entries).is_err());
    source.app_overrides[0].slots.pop();
    source.app_overrides[0].slots[0].action = legacy("剪贴板", 8).action;
    assert_eq!(
        list(&source, &bindings, &none),
        [entries[1].clone(), entries[3].clone()]
    );
    source.app_overrides.clear();
    source.slots[0].action = source.slots[1].action.clone();
    assert!(list(&source, &bindings, &none).is_empty());
}

fn common() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        legacy("搜索选中", 1),
        legacy("打开网页", 2),
        legacy("书签菜单", 3),
        legacy("自定义选中收藏", 4),
        legacy("自定义网页收藏", 5),
    ];
    position_slots(&mut wheel.slots);
    wheel
}

fn six_layouts(first: WheelSlot, second: WheelSlot) -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        first,
        second,
        slot("文件菜单", plugin(Verb::FileMenu)),
        slot("剪贴板", plugin(Verb::ClipToggle)),
    ];
    position_slots(&mut wheel.slots);
    for process in [
        "Chrome.EXE",
        "@desktop",
        "Code.exe",
        "reader.exe",
        "WINWORD.EXE",
    ] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    wheel
}

pub(in crate::reflex_home::direct) fn collection_routes() -> WheelDefinition {
    six_layouts(legacy("选中收藏", 1), legacy("网页收藏", 2))
}

pub(in crate::reflex_home::direct) fn settings_and_notes() -> WheelDefinition {
    let mut wheel = six_layouts(legacy("设置菜单", 7), legacy("云笔记", 8));
    for app in &mut wheel.app_overrides[3..] {
        app.slots[1].label = "其他操作".into();
        app.slots[1].action = ActionSpec::Notification;
    }
    wheel
}

/// 六个布局共 23 个旧入口。两个直连格和其他普通格用来核对未选项没有漂移。
pub(in crate::reflex_home::direct) fn collection_and_extras() -> WheelDefinition {
    let mut wheel = collection_routes();
    let notes = settings_and_notes();
    let layouts = std::iter::once(&mut wheel.slots)
        .chain(wheel.app_overrides.iter_mut().map(|app| &mut app.slots));
    let additions =
        std::iter::once(notes.slots).chain(notes.app_overrides.into_iter().map(|app| app.slots));
    for (slots, extra) in layouts.zip(additions) {
        for (sector, mut slot) in extra.into_iter().take(2).enumerate() {
            slot.position = Some(WheelPosition {
                ring: 1,
                sector: sector as u8,
                sectors: 8,
                half_step: true,
            });
            slots.push(slot);
        }
    }
    let desktop = &mut wheel.app_overrides[1];
    assert_eq!(desktop.process, "@desktop");
    let mut hidden = desktop.slots[4].clone();
    hidden.label = "贴边隐藏".into();
    hidden.position.as_mut().unwrap().sector = 7;
    let ActionSpec::External(call) = &mut hidden.action else {
        panic!("设置菜单应是旧外部入口");
    };
    call.command.args[0] = "quicker:runaction:12345678-1234-4abc-8def-0123456789f1".into();
    call.disabled_reason = Some("已停用".into());
    desktop.slots.push(hidden);
    wheel.validate().unwrap();
    wheel
}

#[test]
fn selected_common_routes_keep_layout_and_use_exact_target_actions() {
    let mut source = common();
    source
        .copy_layout_to_application(None, "Reader.EXE")
        .unwrap();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 6);
    for (entry, action) in
        routes[3..]
            .iter()
            .zip(["search-google-hk-128", "open-links", "bookmarks"])
    {
        assert_eq!(entry["wheel_route"]["action"], action);
        assert_eq!(entry["wheel_route"]["operation"], "replace");
        assert_eq!(entry["wheel_route"]["process"], "Reader.EXE");
    }
    let change = plan(&source, &bindings, &none, &routes[3..]).unwrap();
    let mut expected = source.clone();
    let slots = &mut expected.app_overrides[0].slots;
    slots[0].action = ActionSpec::Selection(SelectionAction::SearchPrefixOrOpenFile {
        url: "https://www.google.com.hk/search?q=%s".into(),
    });
    slots[1].action = ActionSpec::Selection(SelectionAction::OpenLinks {});
    slots[2].action = plugin(Verb::Bookmarks);
    assert_eq!(change.after, expected);
    assert_eq!(change.rows[0].route, Route::SearchPrefix);
    assert_eq!(change.rows[1].route, Route::OpenLinks);
    assert_eq!(change.rows[2].route, Route::EaClip(Verb::Bookmarks));
    assert_eq!(list(&expected, &bindings, &none), routes[..3]);
    let blocked = ExcludedApplications::new(vec!["reader".into()]).unwrap();
    assert_eq!(list(&source, &bindings, &blocked), routes[..3]);
    assert!(plan(&source, &bindings, &blocked, &routes).is_err());
}

#[test]
fn common_routes_exclude_aliases_conflicting_sources_and_shadowed_slots() {
    let mut source = common();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    source.copy_layout_to_application(None, "@desktop").unwrap();
    let slots = &mut source.app_overrides[0].slots;
    slots[0].label = "另一个用途".into();
    slots[1].action = legacy("打开网页", 8).action;
    slots[2].label = "场景动作".into();
    slots[2].scene = Some("work".into());
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &routes).is_err());

    source.app_overrides.clear();
    let mut scene = slot(" 打开网页 ", ActionSpec::Notification);
    scene.scene = Some("work".into());
    scene.position = source.slots[0].position;
    source.slots.push(scene);
    assert_eq!(list(&source, &bindings, &none), routes[2..]);
    source.slots[2].scene = Some("work".into());
    assert!(list(&source, &bindings, &none).is_empty());
}

#[test]
fn common_and_history_routes_mix_without_inventing_new_chrome_actions() {
    let mut source = common();
    source
        .copy_layout_to_application(None, "chrome.exe")
        .unwrap();
    source.slots = self::source().slots;
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 7);
    let mut expected = source.clone();
    expected.slots[1].action = plugin(Verb::FileMenu);
    expected.app_overrides[0].slots[1].action =
        ActionSpec::Selection(SelectionAction::OpenLinks {});
    let requested = [routes[3].clone(), routes[1].clone()];
    let change = plan(&source, &bindings, &none, &requested).unwrap();
    assert_eq!(change.after, expected);
    assert_eq!(change.rows[0].route, Route::EaClip(Verb::FileMenu));
    assert_eq!(change.rows[1].route, Route::OpenLinks);
    let mut forged = routes[5].clone();
    forged["wheel_route"]["action"] = json!("open-links");
    assert!(plan(&source, &bindings, &none, &[forged]).is_err());
}

#[test]
fn reused_ids_and_nonstandard_commands_do_not_supply_common_routes() {
    let mut source = common();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    let mut scene = legacy("搜索选中", 2);
    scene.scene = Some("work".into());
    scene.position = source.slots[4].position;
    source
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    source.app_overrides[0].slots = vec![source.slots[4].clone(), scene];
    assert_eq!(
        list(&source, &bindings, &none),
        [routes[0].clone(), routes[2].clone()]
    );

    source.app_overrides.clear();
    source.slots[4].label = "文件菜单".into();
    source.slots[4].action = source.slots[0].action.clone();
    let ActionSpec::External(disabled) = &mut source.slots[1].action else {
        panic!()
    };
    disabled.disabled_reason = Some("已停用".into());
    let ActionSpec::External(extra) = &mut source.slots[2].action else {
        panic!()
    };
    extra.command.args.push("custom".into());
    let remaining = list(&source, &bindings, &none);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["wheel_route"]["action"], "file-menu");
}

#[test]
fn chrome_addition_needs_no_legacy_action_and_does_not_force_a_pair() {
    let mut source = Wheels::default().wheels.remove(0);
    position_slots(&mut source.slots);
    source
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[1]["wheel_route"]["operation"], "add");
    assert_eq!(routes[1]["wheel_route"]["action"], "clip-toggle");
    let change = plan(&source, &bindings, &none, &routes[1..]).unwrap();
    assert!(change.rows[0].added);
    assert!(change
        .quick_picks(change.extras(&bindings, &none))
        .is_none());
    let mut expected = source.clone();
    expected.app_overrides[0].slots.push(WheelSlot {
        label: "剪贴板".into(),
        action: plugin(Verb::ClipToggle),
        scene: None,
        position: Some(change.rows[0].position),
    });
    assert_eq!(change.after, expected);
    assert!(plan(&expected, &bindings, &none, &routes[1..]).is_err());
    assert_eq!(list(&expected, &bindings, &none).len(), 1);
    bindings[0].spec.process_scope.allow = vec!["code.exe".into()];
    assert!(list(&source, &bindings, &none).is_empty());
}

#[test]
fn excludes_implicit_ambiguous_and_shadowed_cells_but_keeps_unrelated_scenes() {
    let mut source = source();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let mut scene = slot("其他", ActionSpec::Notification);
    scene.scene = Some("work".into());
    scene.position = Some(WheelPosition {
        ring: 1,
        sector: 0,
        sectors: 8,
        half_step: true,
    });
    source.slots.push(scene.clone());
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 2);
    assert_eq!(
        plan(&source, &bindings, &none, &routes)
            .unwrap()
            .after
            .slots[2],
        scene
    );
    source.slots[2].label = " 文件菜单 ".into();
    assert_eq!(list(&source, &bindings, &none), routes[..1]);
    source.slots[2].position = source.slots[0].position;
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &routes).is_err());
    source.slots.pop();
    source
        .copy_layout_to_application(None, "reader.exe")
        .unwrap();
    for slot in &mut source.app_overrides[0].slots {
        slot.position = None;
    }
    assert_eq!(list(&source, &bindings, &none), routes);
    source.app_overrides[0].slots[0].action = clipboard(json!({"dataRoot":"other"}));
    assert_eq!(list(&source, &bindings, &none), routes[1..]);
}

#[test]
fn requires_exact_current_entries_and_an_enabled_trigger() {
    let source = source();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    let reject = |changes: &[Value]| assert!(plan(&source, &bindings, &none, changes).is_err());
    reject(&[]);
    reject(&[routes[0].clone(), routes[0].clone()]);
    for (key, value) in [
        ("wheel", json!("other")),
        ("process", json!("chrome.exe")),
        ("action", json!("reopen")),
        ("operation", json!("add")),
        ("args", json!([])),
        ("position", json!({"ring":0})),
    ] {
        let mut edited = routes.clone();
        edited[1]["wheel_route"][key] = value;
        reject(&edited);
    }
    let mut edited = routes.clone();
    edited[0]["extra"] = json!(null);
    reject(&edited);
    let mut edited = routes.clone();
    edited[0]["wheel_route"]
        .as_object_mut()
        .unwrap()
        .remove("process");
    reject(&edited);
    bindings[0].enabled = false;
    assert!(list(&source, &bindings, &none).is_empty());
    assert!(plan(&source, &bindings, &none, &routes).is_err());
    bindings[0].enabled = true;
    bindings[0].action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: "other".into(),
    });
    assert!(list(&source, &bindings, &none).is_empty());
}

const DESKTOP: usize = 2;
const CHROME: usize = 3;

pub(in crate::reflex_home::direct) fn application_routes() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        legacy("空白页", 1),
        legacy("获取网址", 2),
        legacy("超链接md", 3),
        legacy("超链接两行", 4),
        legacy("重开", 5),
        legacy("重开", 5),
        legacy("其他操作", 6),
        legacy("自定义设置菜单", 7),
        legacy("无痕打开", 8),
        slot("文件菜单", plugin(Verb::FileMenu)),
        slot("剪贴板", plugin(Verb::ClipToggle)),
    ];
    position_slots(&mut wheel.slots);
    wheel.slots[5].position = Some(WheelPosition {
        ring: 2,
        sector: 4,
        sectors: 8,
        half_step: true,
    });
    for process in [
        "chrome",
        "msedge.exe",
        "@desktop",
        "Chrome.EXE",
        "explorer.exe",
    ] {
        wheel.copy_layout_to_application(None, process).unwrap();
    }
    wheel.validate().unwrap();
    wheel
}

#[test]
fn chrome_and_desktop_change_only_requested_positions_and_reopen_can_finish_later() {
    use crate::browser_actions::{BrowserAction, BrowserCommand};
    let source = application_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    assert_eq!(routes.len(), 8);
    let mut expected = source.clone();
    for (index, (id, command)) in [
        ("chrome-open-blank", BrowserCommand::OpenBlank),
        ("chrome-copy-url", BrowserCommand::CopyUrl),
        ("chrome-copy-markdown", BrowserCommand::CopyMarkdown),
        ("chrome-copy-title-url", BrowserCommand::CopyTitleUrl),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(routes[index]["wheel_route"]["process"], "Chrome.EXE");
        assert_eq!(routes[index]["wheel_route"]["action"], id);
        expected.app_overrides[CHROME].slots[index].action = ActionSpec::Browser(BrowserAction {
            command,
            profile: None,
        });
    }
    for route in &routes[4..6] {
        assert_eq!(route["wheel_route"]["process"], "@desktop");
        assert_eq!(route["wheel_route"]["action"], "reopen");
    }
    expected.app_overrides[DESKTOP].slots[4].action = plugin(Verb::Reopen);
    let first = plan(&source, &bindings, &none, &routes[..5]).unwrap();
    assert_eq!(first.after, expected);
    assert!(first.rows.iter().all(|row| !row.added));
    assert_eq!(
        list(&first.after, &bindings, &none),
        [routes[5].clone(), routes[7].clone()]
    );
    assert!(plan(&first.after, &bindings, &none, &routes[4..6]).is_err());
    expected.app_overrides[DESKTOP].slots[5].action = plugin(Verb::Reopen);
    let second = plan(&first.after, &bindings, &none, &routes[5..6]).unwrap();
    assert_eq!(second.after, expected);
    assert!(list(&expected, &bindings, &none).is_empty());
}

#[test]
fn reopen_and_list_can_be_applied_together_or_in_either_order_with_original_review_labels() {
    let source = application_routes();
    let bindings = trigger(&source);
    let desktop = ExcludedApplications::new(vec!["chrome".into()]).unwrap();
    let routes = list(&source, &bindings, &desktop);
    assert_eq!(routes.len(), 4);
    for i in 0..2 {
        let mut expected = routes[i].clone();
        expected["wheel_route"]["action"] = json!("reopen-list");
        assert_eq!(routes[i + 2], expected);
    }
    let mut expected = source.clone();
    let slots = &mut expected.app_overrides[DESKTOP].slots;
    slots[4].action = plugin(Verb::Reopen);
    slots[5].action = plugin(Verb::ReopenList);
    slots[5].label = "重开列表".into();
    let both = plan(
        &source,
        &bindings,
        &desktop,
        &[routes[3].clone(), routes[0].clone()],
    )
    .unwrap();
    assert_eq!(both.after, expected);
    assert_eq!(both.rows[1].label, "重开");
    assert_eq!(both.rows[1].route, Route::EaClip(Verb::ReopenList));
    for (first, second) in [(0, 3), (3, 0)] {
        let change = plan(&source, &bindings, &desktop, &routes[first..=first]).unwrap();
        let finished = plan(&change.after, &bindings, &desktop, &routes[second..=second]).unwrap();
        assert_eq!(finished.after, expected);
    }
}

#[test]
fn same_position_alternatives_and_multiple_lists_are_rejected_before_any_change() {
    let source = application_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    for (i, j) in [(4, 6), (7, 5), (6, 7)] {
        let requested = [routes[0].clone(), routes[i].clone(), routes[j].clone()];
        assert!(plan(&source, &bindings, &none, &requested).is_err());
    }
    for (label, action) in [
        (" 重开列表 ", ActionSpec::Notification),
        ("另一个名字", plugin(Verb::ReopenList)),
    ] {
        let mut existing = source.clone();
        let entry = &mut existing.app_overrides[DESKTOP].slots[7];
        entry.scene = Some("work".into());
        entry.label = label.into();
        entry.action = action;
        assert_eq!(list(&existing, &bindings, &none), routes[..6]);
        assert!(plan(&existing, &bindings, &none, &routes[7..]).is_err());
        assert!(plan(&existing, &bindings, &none, &routes[4..6]).is_ok());
    }
}

#[test]
fn application_routes_require_their_own_foreground_trigger_and_respect_exclusions() {
    let source = application_routes();
    let mut bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    let exclude = |name: &str| ExcludedApplications::new(vec![name.to_owned()]).unwrap();
    assert_eq!(list(&source, &bindings, &exclude("CHROME")), routes[4..]);
    assert_eq!(
        list(&source, &bindings, &exclude("explorer.exe")),
        routes[..4]
    );
    bindings[0].spec.process_scope.allow = vec!["chrome".into()];
    assert_eq!(list(&source, &bindings, &none), routes[..4]);
    assert!(plan(&source, &bindings, &none, &routes[..6]).is_err());
    bindings[0].spec.process_scope.identity = omnitrigger_core::ProcessIdentity::ShellContext;
    bindings[0].spec.process_scope.allow = vec!["desktop".into()];
    assert_eq!(list(&source, &bindings, &none), routes[4..]);
    bindings[0].spec.process_scope.allow = vec!["taskbar".into()];
    assert!(list(&source, &bindings, &none).is_empty());
}

#[test]
fn same_name_other_commands_shared_ids_and_existing_targets_veto_ambiguous_routes() {
    let mut source = application_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let chrome = &mut source.app_overrides[CHROME].slots;
    // “空白页”的别名与原调用不符，且借用了 Markdown 的编号。
    chrome[6].label = "about:blank".into();
    chrome[6].action = chrome[2].action.clone();
    chrome[7].action = chrome_links::LINKS[0].action();
    chrome[8].action = chrome[3].action.clone();
    chrome[8].scene = Some("work".into());
    let mut ambiguous = source.clone();
    for other in [
        ActionSpec::Notification,
        legacy("重开", 10).action,
        plugin(Verb::FileMenu),
    ] {
        ambiguous.app_overrides[DESKTOP].slots[5].action = other;
        assert!(list(&ambiguous, &bindings, &none).is_empty());
    }
    let desktop = &mut source.app_overrides[DESKTOP].slots;
    desktop[6].action = desktop[4].action.clone();
    assert!(list(&source, &bindings, &none).is_empty());
}

#[test]
fn scene_coverage_and_implicit_positions_never_become_application_routes() {
    let mut source = application_routes();
    let bindings = trigger(&source);
    let none = ExcludedApplications::default();
    let routes = list(&source, &bindings, &none);
    for (layout, index) in [(CHROME, 0), (DESKTOP, 4)] {
        let slots = &mut source.app_overrides[layout].slots;
        let mut shadow = slot("场景覆盖", ActionSpec::Notification);
        shadow.scene = Some("work".into());
        shadow.position = slots[index].position;
        slots.push(shadow);
    }
    source.app_overrides[CHROME].slots[1].scene = Some("work".into());
    let kept = [
        routes[2].clone(),
        routes[3].clone(),
        routes[5].clone(),
        routes[7].clone(),
    ];
    assert_eq!(list(&source, &bindings, &none), kept);
    assert!(plan(&source, &bindings, &none, &routes[..6]).is_err());
    for app in &mut source.app_overrides {
        app.slots.truncate(6);
        for slot in &mut app.slots {
            slot.position = None;
            slot.scene = None;
        }
    }
    assert!(list(&source, &bindings, &none).is_empty());
}
