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
    check(proposal(&path, Verb::SaveSelectedFiles)).unwrap();
    check(proposal(&path, Verb::SaveTypedLink)).unwrap();
    for verb in [Verb::SavePageLink, Verb::CollectPage] {
        let err = check(proposal(&path, verb)).unwrap_err();
        assert_eq!(err.code, "action_unavailable");
        assert!(err.reason.contains("连接器"));
    }
    assert_eq!(loads, 6);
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
