use super::*;
use crate::eaclip::Verb;
use crate::wheels::{WheelActionRef, WheelPosition};
fn fixture() -> (tempfile::TempDir, PathBuf, Request) {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("bindings.json");
    let mut wheel = Wheels::default().wheels.remove(0);
    for (i, slot) in wheel.slots.iter_mut().enumerate() {
        slot.position = Some(WheelPosition {
            ring: 0,
            sector: i as u8,
            sectors: 8,
            half_step: false,
        });
    }
    wheel
        .copy_layout_to_application(None, "chrome.exe")
        .unwrap();
    let mut bindings = defaults();
    bindings[0].action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    bindings[0].enabled = true;
    let mut settings: Value = serde_json::from_str(&initial_document().unwrap()).unwrap();
    settings["bindings"][0] = binding_value(&bindings[0]);
    fs::write(&config, settings.to_string()).unwrap();
    fs::write(
        config.with_file_name("wheels.json"),
        json!({"version":6,"wheels":[wheel]}).to_string(),
    )
    .unwrap();
    let data = list(&config, &wheel.id).unwrap();
    let items = data["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let clip = items
        .iter()
        .find(|item| item["wheel_route"]["action"] == "clip-toggle")
        .unwrap();
    let request = Request {
        title: "Chrome 剪贴板".into(),
        base: Some(data["base"].as_str().unwrap().to_string()),
        changes: vec![clip.clone()],
    };
    (temp, config, request)
}
fn check(config: &Path, request: Request, save: bool) -> Result<Preview, Rejection> {
    stage_checked(config, request, save, |_| panic!("不检查或执行外部动作"))
}

#[test]
fn chrome_quicker_pair_replaces_in_place_and_never_exposes_old_commands() {
    let (_dir, path, add) = fixture();
    let mut wheel = Wheels::load(&path).unwrap().wheels.remove(0);
    for (i, name) in ["文件菜单", "剪贴板"].into_iter().enumerate() {
        let slot = &mut wheel.app_overrides[0].slots[i];
        slot.label = name.into();
        slot.action = ActionSpec::External(crate::external_action::ExternalAction {
            provider: "Quicker".into(),
            command: crate::execution::CommandAction {
                program: r"C:\Private Tools\QuickerStarter.exe".into(),
                args: vec![format!(
                    "quicker:runaction:22345678-1234-4abc-8def-0123456789a{i}"
                )],
                working_directory: None,
            },
            disabled_reason: None,
        });
    }
    let file = path.with_file_name("wheels.json");
    let text = json!({"version":6,"wheels":[wheel]}).to_string();
    fs::write(&file, &text).unwrap();
    let catalog = list(&path, &wheel.id).unwrap();
    assert!(!catalog.to_string().contains("Private Tools"));
    assert!(!catalog.to_string().contains("22345678-"));
    let changes = catalog["items"].as_array().unwrap().clone();
    assert_eq!(changes.len(), 2);
    assert!(changes
        .iter()
        .all(|item| item["wheel_route"]["operation"] == "replace"));
    let mut request = Request {
        title: "Chrome 文件菜单与剪贴板".into(),
        base: Some(catalog["base"].as_str().unwrap().into()),
        changes,
    };
    let preview = check(&path, request.clone(), false).unwrap();
    let change = preview.routes.unwrap();
    assert_eq!(change.before, wheel);
    for (i, verb) in [Verb::FileMenu, Verb::ClipToggle].into_iter().enumerate() {
        wheel.app_overrides[0].slots[i].action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
    }
    assert_eq!(change.after, wheel);
    request.changes = add.changes;
    assert!(check(&path, request, true).is_err());
    assert!(pending(&path, false).unwrap().is_none());
    assert_eq!(fs::read_to_string(file).unwrap(), text);
}

#[test]
fn editing_a_layout_is_local_even_when_available_note_choices_cannot_be_resolved() {
    let (_dir, path, _) = fixture();
    let mut wheel = Wheels::load(&path).unwrap().wheels.remove(0);
    let slots = &mut wheel.app_overrides[0].slots;
    for (i, label) in ["设置菜单", "云笔记"].into_iter().enumerate() {
        let command = crate::execution::CommandAction {
            program: r"C:\Synthetic Tools\QuickerStarter.exe".into(),
            args: vec![format!(
                "quicker:runaction:12345678-1234-4abc-8def-0123456789a{i}"
            )],
            working_directory: None,
        };
        slots[i].label = label.into();
        slots[i].action = ActionSpec::External(crate::external_action::ExternalAction {
            provider: "Quicker".into(),
            command,
            disabled_reason: None,
        });
    }
    let source = json!({"version":6,"wheels":[wheel]}).to_string();
    let file = path.with_file_name("wheels.json");
    fs::write(&file, &source).unwrap();
    fs::write(path.with_file_name("plugins.json"), b"invalid").unwrap();
    let catalog = list(&path, &wheel.id).unwrap();
    let entry = |action: &str| {
        catalog["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["wheel_route"]["action"] == action)
            .unwrap()
            .clone()
    };
    let request = Request {
        title: "编辑 Chrome 轮盘".into(),
        base: Some(catalog["base"].as_str().unwrap().into()),
        changes: vec![entry("edit-wheel")],
    };
    for verb in [Verb::OpenFavorites, Verb::NewNote, Verb::SearchFavorites] {
        let mut mixed = request.clone();
        mixed.changes.push(entry(verb.id()));
        assert!(stage_cli(&path, mixed, true, false).is_err());
        assert!(pending(&path, false).unwrap().is_none());
    }
    let preview = stage_cli(&path, request, true, false).unwrap();
    let mut expected = wheel.clone();
    let changed = &mut expected.app_overrides[0].slots[0];
    changed.label = "编辑轮盘".into();
    changed.action = ActionSpec::EditWheel {};
    let change = preview.routes.unwrap();
    assert_eq!(change.after, expected);
    assert_eq!(
        pending(&path, false).unwrap().unwrap().routes.unwrap(),
        change
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
}

#[test]
fn only_current_page_collection_checks_the_browser_before_eaclip() {
    let (_dir, path, request) = fixture();
    let mut preview = check(&path, request, false).unwrap();
    let change = std::rc::Rc::get_mut(preview.routes.as_mut().unwrap()).unwrap();
    // 未安装连接器且插件文件有误。用两个独立错误核对依赖，不探测真实宿主。
    fs::write(path.with_file_name("plugins.json"), b"invalid").unwrap();
    let plugin_error = check_dependencies(&path, false, change).unwrap_err();
    assert!(!plugin_error.contains("浏览器连接器"));
    for verb in [
        Verb::CollectCopy,
        Verb::SaveSelectedLink,
        Verb::SaveTypedLink,
        Verb::SavePageLink,
    ] {
        change.rows[0].route = routes::Route::EaClip(verb);
        let reason = check_dependencies(&path, false, change).unwrap_err();
        if verb == Verb::SavePageLink {
            assert!(reason.contains("浏览器连接器"), "{reason}");
        } else {
            assert_eq!(reason, plugin_error);
        }
    }
    assert!(pending(&path, false).unwrap().is_none());
}

#[test]
fn route_request_cannot_replace_a_binding_or_hide_another_change() {
    let (_dir, path, request) = fixture();
    assert!(stage_cli(&path, request.clone(), true, true).is_err());
    let preview = check(&path, request.clone(), false).unwrap();
    assert!(pending(&path, false).unwrap().is_none());
    let change = preview.routes.as_ref().unwrap();
    assert_eq!(change.rows.len(), 1);
    assert_eq!(
        change.rows[0].route,
        routes::Route::EaClip(Verb::ClipToggle)
    );
    assert!(change.rows[0].added);
    let mut invalid = request.clone();
    invalid.base = None;
    assert!(check(&path, invalid, true).is_err());
    for extra in [request.changes[0].clone(), binding_value(&defaults()[0])] {
        let mut mixed = request.clone();
        mixed.changes.push(extra);
        assert!(check(&path, mixed.clone(), true).is_err());
        mixed.changes.reverse();
        assert!(check(&path, mixed, true).is_err());
    }
    assert!(pending(&path, false).unwrap().is_none());
    assert!(!has_undo(&path));
}

#[test]
fn route_proposal_holds_the_review_lock_and_rejects_changes_in_either_file() {
    for file in ["bindings.json", "wheels.json"] {
        let (_dir, path, request) = fixture();
        let first = check(&path, request.clone(), true).unwrap();
        let held = first.lock_routes(&path, &first.next).unwrap();
        assert!(discard(&path, Some(&first)).is_err());
        drop(held);
        let source = path.with_file_name(file);
        let raw = fs::read_to_string(&source).unwrap();
        fs::write(&source, format!("{raw}\n")).unwrap();
        assert!(pending(&path, false).is_err());
        assert!(first.lock_routes(&path, &first.next).is_err());
        discard(&path, None).unwrap();
        assert!(check(&path, request, true).is_err());
        assert!(pending(&path, false).unwrap().is_none());
    }
}

#[test]
fn local_wheel_save_blocks_proposals_only_until_the_guard_is_dropped() {
    let (_dir, config, request) = fixture();
    let draft = path_for(&config, false).unwrap();
    let undo = path_for(&config, true).unwrap();
    fs::write(&undo, b"previous undo").unwrap();

    let guard = lock_without_proposal(&config).unwrap();
    assert!(lock_without_proposal(&config).is_err());
    assert!(check(&config, request.clone(), true).is_err());
    assert!(!draft.try_exists().unwrap());
    assert_eq!(fs::read(&undo).unwrap(), b"previous undo");
    // 保存方仍可按原顺序锁定并复核两个配置文件。
    {
        let _bindings = lock_config(&config, "热键").unwrap();
        let _wheels = lock_config(&config.with_file_name("wheels.json"), "轮盘").unwrap();
    }
    drop(guard);
    check(&config, request, true).unwrap();
    let original = fs::read(&draft).unwrap();
    assert!(lock_without_proposal(&config).is_err());
    assert_eq!(fs::read(&draft).unwrap(), original);
}

#[test]
fn local_wheel_save_preserves_invalid_drafts_and_releases_the_lock_on_error() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("bindings.json");
    let draft = path_for(&config, false).unwrap();
    fs::write(&draft, b"invalid draft").unwrap();
    assert!(lock_without_proposal(&config).is_err());
    assert_eq!(fs::read(&draft).unwrap(), b"invalid draft");
    let _guard = lock_config(&draft, "定制方案").unwrap();
    assert!(!path_for(&config, true).unwrap().try_exists().unwrap());
}

#[test]
fn local_wheel_save_rejects_non_file_draft_or_lock() {
    for invalid_lock in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("bindings.json");
        let draft = path_for(&config, false).unwrap();
        let invalid = if invalid_lock {
            config_lock_path(&draft).unwrap()
        } else {
            draft
        };
        fs::create_dir(&invalid).unwrap();
        assert!(lock_without_proposal(&config).is_err());
        assert!(invalid.is_dir());
    }
}
