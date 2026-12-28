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
