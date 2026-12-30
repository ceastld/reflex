use super::*;
use std::{fs, path::Path};

fn fixture(config: &Path, bindings: &[Binding]) -> Vec<Binding> {
    let document = serde_json::json!({
        "version": 25,
        "bindings": bindings.iter().map(reflex::binding_value).collect::<Vec<_>>()
    });
    fs::write(config, document.to_string()).unwrap();
    settings::load_from(config).unwrap()
}

#[test]
fn only_unmodified_examples_and_their_exact_legacy_messages_are_picked() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("bindings.json");
    let mut bindings = settings::defaults();
    for name in ["Reflex", "OmniTrigger", "OmniTrig"] {
        bindings[0].message = format!("CapsLock + W 已触发，{name} 工作正常。");
        let live = fixture(&config, &bindings);
        let review = Review::new(&config, &live).unwrap();
        assert_eq!(review.picked, HashSet::from([1, 2, 3]));
        assert_eq!(review.rows.len(), 3);
    }
    bindings[0].message.push_str("自定义");
    bindings[1].spec.process_scope.allow.push("chrome".into());
    bindings[2].spec.id = 30;
    let live = fixture(&config, &bindings);
    let review = Review::new(&config, &live).unwrap();
    assert!(review.picked.is_empty());
    assert_eq!(review.rows.len(), 3);
    assert!(review.request(&live).is_err());
}

#[test]
fn only_selected_notices_are_disabled_after_confirmation_and_undo_restores_them() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("bindings.json");
    let mut bindings = settings::defaults();
    bindings[0].message = "我的提醒".into();
    bindings[2].enabled = false;
    let live = fixture(&config, &bindings);
    let before = fs::read(&config).unwrap();
    let mut review = Review::new(&config, &live).unwrap();
    let mut ids: Vec<_> = review.rows.iter().map(|b| b.spec.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, [1, 2]);
    assert_eq!(review.picked, HashSet::from([2]));
    review.toggle(2);
    assert!(review.request(&live).is_err());
    review.toggle(1);
    let request = review.request(&live).unwrap();
    let plan = reflex::stage(&config, request, true).unwrap();
    assert_eq!(plan.ids, [1]);
    assert_eq!(fs::read(&config).unwrap(), before);
    assert!(plan.commit(&config, &live).unwrap().is_none());
    let saved = settings::load_from(&config).unwrap();
    let mut expected = live.clone();
    expected[0].enabled = false;
    assert!(settings::same_bindings(&saved, &expected));
    let undo = reflex::pending(&config, true).unwrap().unwrap();
    assert!(undo.commit(&config, &saved).unwrap().is_none());
    assert!(settings::same_bindings(
        &live,
        &settings::load_from(&config).unwrap()
    ));
}

#[test]
fn stale_review_cannot_disable_an_edited_notification() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("bindings.json");
    let live = fixture(&config, &settings::defaults());
    let review = Review::new(&config, &live).unwrap();
    let request = review.request(&live).unwrap();
    let mut edited = live.clone();
    edited[0].message = "改过的提醒".into();
    assert!(review.request(&edited).is_err());
    let updated = fixture(&config, &edited);
    assert!(reflex::stage(&config, request, true).is_err());
    assert!(!reflex::has_pending(&config).unwrap());
    assert!(settings::same_bindings(
        &updated,
        &settings::load_from(&config).unwrap()
    ));
}
