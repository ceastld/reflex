use super::*;
use crate::{eaclip::Verb, plugins::Plugins};

fn proposal(path: &Path, verb: Verb) -> Request {
    let (snapshot, base) = snapshot(path).unwrap();
    let mut binding = snapshot.configuration.bindings[0].clone();
    binding.action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
    Request {
        title: "修改快捷键".into(),
        base: Some(base),
        changes: vec![binding_value(&binding)],
    }
}

#[test]
fn check_and_propose_reject_disabled_or_unreadable_eaclip_without_leaving_a_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    let request = proposal(&path, Verb::SearchToggle);
    for (file, reason) in [(None, "尚未启用"), (Some("{"), "格式有误")] {
        if let Some(text) = file {
            fs::write(dir.path().join("plugins.json"), text).unwrap();
        }
        for test_data in [false, true] {
            for save in [false, true] {
                let err = stage_cli(&path, request.clone(), save, test_data).unwrap_err();
                assert_eq!(err.code, "action_unavailable");
                assert!(err.reason.contains(reason), "{err:?}");
                assert!(pending(&path, false).unwrap().is_none());
            }
        }
    }
    assert!(!path.exists());
}

#[test]
fn test_profile_accepts_local_search_and_history_only_and_rejects_invalid_references() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    fs::write(
        dir.path().join("plugins.json"),
        r#"{"version":1,"raishot":{"enabled":false,"cliPath":""},"eaclipEnabled":true}"#,
    )
    .unwrap();
    for verb in [Verb::SearchToggle, Verb::ClipToggle] {
        stage_cli(&path, proposal(&path, verb), false, true).unwrap();
    }
    for verb in [
        Verb::FileMenu,
        Verb::ClipboardMenu,
        Verb::WindowMenu,
        Verb::TextMenu,
        Verb::SearchClipboard,
        Verb::SavePageLink,
        Verb::ClipShow,
        Verb::SaveSelectedFiles,
        Verb::SaveTypedLink,
    ] {
        let err = stage_cli(&path, proposal(&path, verb), true, true).unwrap_err();
        assert_eq!(err.code, "action_unavailable");
        assert!(err.reason.contains("测试档"));
    }
    for (field, value) in [
        ("actionVersion", json!(2)),
        ("actionId", json!("missing")),
        ("parameters", json!({"line":"other"})),
    ] {
        let mut request = proposal(&path, Verb::SearchToggle);
        request.changes[0]["action"][field] = value;
        assert_eq!(
            stage_cli(&path, request, true, true).unwrap_err().code,
            "action_unavailable"
        );
    }
    assert!(pending(&path, false).unwrap().is_none());
}

#[test]
fn daily_plan_checks_installation_once_and_only_requires_connector_for_page_actions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    let mut request = proposal(&path, Verb::SearchToggle);
    let mut second = defaults()[1].clone();
    second.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::Bookmarks));
    request.changes.push(binding_value(&second));
    let mut loads = 0;
    let mut check = |request| {
        stage_cli_with(&path, request, false, false, || {
            loads += 1;
            let mut plugins = Plugins::default();
            plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 11)));
            Ok(plugins)
        })
    };
    check(request).unwrap();
    check(proposal(&path, Verb::ClipShow)).unwrap();
    check(proposal(&path, Verb::ClipboardMenu)).unwrap();
    check(proposal(&path, Verb::WindowMenu)).unwrap();
    check(proposal(&path, Verb::TextMenu)).unwrap();
    check(proposal(&path, Verb::SearchClipboard)).unwrap();
    check(proposal(&path, Verb::SaveSelectedFiles)).unwrap();
    check(proposal(&path, Verb::SaveTypedLink)).unwrap();
    for verb in [Verb::SavePageLink, Verb::CollectPage] {
        let err = check(proposal(&path, verb)).unwrap_err();
        assert_eq!(err.code, "action_unavailable");
        assert!(err.reason.contains("连接器"));
    }
    assert_eq!(loads, 10);
}

#[test]
fn one_clipboard_hotkey_covers_both_sides_and_respects_a_pending_plan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    let draft = Request {
        title: "用 Ctrl+Shift+Q 切换剪贴板".into(),
        base: None,
        changes: vec![json!({
            "message": "剪贴板历史", "enabled": true,
            "held":[{"kind":"key","value":17},{"kind":"key","value":16}],
            "activation":{"kind":"press","value":{"kind":"key","value":81}},
            "keyboard":{"matching":{"kind":"observed_modifiers"}},
            "action":{"kind":"plugin","pluginId":"eaclip","actionId":"clip-toggle",
                      "actionVersion":1,"parameters":{}}
        })],
    };
    let stage_clip = |request: Request, save| {
        stage_cli_with(&path, request, save, false, || {
            let mut plugins = Plugins::default();
            plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 11)));
            Ok(plugins)
        })
    };
    let saved = stage_clip(draft.clone(), true).unwrap();
    let item = saved.after(saved.ids[0]).unwrap();
    assert_eq!(labels(item), ["Ctrl", "Shift", "Q"]);
    assert_eq!(
        item.spec.keyboard.matching,
        KeyboardMatching::ObservedModifiers
    );
    assert_eq!(
        item.action,
        ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle))
    );
    let mut other = draft.clone();
    other.title = "另一个方案".into();
    assert!(stage_clip(other, true)
        .unwrap_err()
        .reason
        .contains("已有待确认"));
    assert_eq!(pending(&path, false).unwrap().unwrap().title, draft.title);
    saved.commit(&path, &defaults()).unwrap();
    assert_eq!(load_from(&path).unwrap(), saved.next);
    assert_eq!(
        stage_clip(draft, false).unwrap_err().code,
        "trigger_conflict"
    );
    let undo = pending(&path, true).unwrap().unwrap();
    undo.commit(&path, &saved.next).unwrap();
    assert_eq!(load_from(&path).unwrap(), defaults());
}

#[test]
fn disabled_edits_other_plugins_and_undo_skip_eaclip_probes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    let mut original = defaults();
    original[0].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchToggle));
    original[2].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
    save_changes(&path, &defaults(), &original).unwrap();
    let mut request = proposal(&path, Verb::SearchToggle);
    request.changes[0]["enabled"] = json!(false);
    let mut other = defaults()[1].clone();
    other.action = ActionSpec::Plugin(PluginActionRef::inspector());
    request.changes.push(binding_value(&other));
    let preview =
        stage_cli_with(&path, request, true, false, || panic!("不应读取插件设置")).unwrap();
    preview.commit(&path, &original).unwrap();
    let undo = pending(&path, true).unwrap().unwrap();
    undo.commit(&path, &preview.next).unwrap();
    assert_eq!(load_from(&path).unwrap(), original);
}
