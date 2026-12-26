use super::*;

fn config() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("bindings.json");
    (root, path)
}

#[test]
fn examples_and_contract_check_without_writing_or_running() {
    let (dir, path) = config();
    let example = reflex::GUIDE
        .split("```json")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    let request: Request = serde_json::from_str(example).unwrap();
    let documented = reflex::stage(&path, request, false).unwrap();
    assert_eq!(
        documented.next,
        reflex::stage(&path, sample(0), false).unwrap().next
    );
    for index in 0..SAMPLES.len() {
        let request = sample(index);
        let count = request.changes.len();
        let result = reflex::stage(&path, request, false).unwrap();
        assert_eq!(result.next.len(), settings::defaults().len() + count);
        assert_eq!(result.ids.len(), count);
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn reject_whole_batch_on_conflict_and_never_overwrite_pending() {
    let (_dir, path) = config();
    let mut conflict = sample(1);
    conflict.changes[2]["activation"]["value"]["value"] = json!(87);
    let rejected = reflex::stage(&path, conflict, true).unwrap_err();
    assert_eq!(json!(rejected)["code"], "trigger_conflict");
    assert_eq!(rejected.conflict, Some([1, 8]));
    assert!(!path.exists());
    assert!(reflex::pending(&path, false).unwrap().is_none());
    let first = reflex::stage(&path, sample(0), true).unwrap();
    assert!(reflex::stage(&path, sample(1), true).is_err());
    assert!(!path.exists());
    reflex::discard(&path, Some(&first)).unwrap();
    let second = reflex::stage(&path, sample(1), true).unwrap();
    assert!(first.commit(&path, &settings::defaults()).is_err());
    assert!(reflex::discard(&path, Some(&first)).is_err());
    reflex::discard(&path, Some(&second)).unwrap();
}

#[test]
fn confirmation_persists_across_restart_then_undo_preserves_existing_bindings() {
    let (_dir, path) = config();
    let old = settings::defaults();
    reflex::stage(&path, sample(0), true).unwrap();
    assert_eq!(settings::load_from(&path).unwrap(), old);
    let draft = reflex::pending(&path, false).unwrap().unwrap();
    assert_eq!(draft.commit(&path, &old).unwrap(), None);
    let saved = settings::load_from(&path).unwrap();
    assert_eq!(saved, draft.next);
    assert!(draft.commit(&path, &old).is_err());
    assert!(reflex::pending(&path, false).unwrap().is_none());
    let undo = reflex::pending(&path, true).unwrap().unwrap();
    assert!(undo.undo);
    assert_eq!(undo.commit(&path, &saved).unwrap(), None);
    assert_eq!(settings::load_from(&path).unwrap(), old);
    assert!(!reflex::has_undo(&path));
}

#[test]
fn mixed_replacement_preserves_scope_and_id_and_is_reversible() {
    let (_dir, path) = config();
    std::fs::write(
        &path,
        include_str!("../../../../examples/mouse-tab-navigation.json"),
    )
    .unwrap();
    let old = settings::load_from(&path).unwrap();
    let (item, base) = reflex::for_edit(&path, 1, &old).unwrap();
    let mut change = reflex::binding_value(&item);
    change["message"] = json!("更名");
    let mut req = sample(1);
    req.changes.push(change);
    assert!(reflex::stage(&path, req.clone(), true).is_err());
    req.base = Some(base);
    let draft = reflex::stage(&path, req, true).unwrap();
    assert_eq!(draft.commit(&path, &old).unwrap(), None);
    let saved = settings::load_from(&path).unwrap();
    assert_eq!(saved[0].message, "更名");
    assert_eq!(saved[0].spec, item.spec);
    assert_eq!(saved[0].context, item.context);
    assert!(!saved[0].enabled);
    let undo = reflex::pending(&path, true).unwrap().unwrap();
    undo.commit(&path, &saved).unwrap();
    assert_eq!(settings::load_from(&path).unwrap(), old);
}

#[test]
fn changed_disk_or_window_rejects_confirmation_and_undo() {
    let (_dir, path) = config();
    let old = settings::defaults();
    let draft = reflex::stage(&path, sample(2), true).unwrap();
    assert!(draft.commit(&path, &old[1..]).is_err());
    draft.commit(&path, &old).unwrap();
    let saved = settings::load_from(&path).unwrap();
    let undo = reflex::pending(&path, true).unwrap().unwrap();
    let next = reflex::stage(&path, sample(0), true).unwrap();
    assert!(undo.commit(&path, &saved).is_err());
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push('\n');
    std::fs::write(&path, &text).unwrap();
    assert!(next.commit(&path, &saved).is_err());
    assert!(reflex::pending(&path, false).is_err());
    reflex::discard(&path, None).unwrap();
    assert!(undo.commit(&path, &saved).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

fn large_text_request(units: usize) -> Request {
    let mut request = sample(1);
    for change in &mut request.changes {
        change["action"] = json!({
            "kind":"local", "version":1,
            "steps":[{"kind":"input_text", "text":"测".repeat(units)}]
        });
    }
    request
}

#[test]
fn review_record_limit_includes_the_stored_base_during_check_and_propose() {
    let (_dir, path) = config();
    let mut request = large_text_request(43_000);
    let padding = 512 * 1024 - serde_json::to_vec(&request).unwrap().len();
    let text = "测".repeat(43_000);
    request.changes[0]["action"]["steps"][0]["text"] = json!(text.clone() + &"a".repeat(padding));
    assert_eq!(serde_json::to_vec(&request).unwrap().len(), 512 * 1024);
    for save in [false, true] {
        assert!(matches!(
            reflex::stage(&path, request.clone(), save),
            Err(e) if e.reason.contains("512 KiB")
        ));
    }
    assert!(reflex::pending(&path, false).unwrap().is_none());
    assert!(!path.exists());

    // 略微缩短正文后仍可提交，预检不会预留额外容量。
    request.changes[0]["action"]["steps"][0]["text"] = json!(text + &"a".repeat(padding - 128));
    reflex::stage(&path, request.clone(), false).unwrap();
    reflex::stage(&path, request, true).unwrap();
    assert!(reflex::pending(&path, false).unwrap().is_some());
}

#[test]
fn undo_record_limit_rejects_small_changes_before_they_block_the_review_slot() {
    let (_dir, path) = config();
    let mut request = large_text_request(45_000);
    for (index, change) in request.changes.iter_mut().enumerate() {
        change["id"] = json!(index + 1);
    }
    let original = serde_json::to_vec(&json!({"version":25,"bindings":request.changes})).unwrap();
    std::fs::write(&path, &original).unwrap();
    let old = settings::load_from(&path).unwrap();
    request.base = Some(reflex::for_edit(&path, 1, &old).unwrap().1);
    for change in &mut request.changes {
        change["action"] = json!({"kind":"notification"});
    }
    for save in [false, true] {
        assert!(matches!(
            reflex::stage(&path, request.clone(), save),
            Err(e) if e.reason.contains("撤销") && e.reason.contains("512 KiB")
        ));
    }
    assert!(std::fs::read(&path).unwrap() == original);
    assert!(reflex::pending(&path, false).unwrap().is_none());
    assert!(!reflex::has_undo(&path));
    request.changes.pop();
    reflex::stage(&path, request, true)
        .unwrap()
        .commit(&path, &old)
        .unwrap();
    assert!(reflex::has_undo(&path));
}
