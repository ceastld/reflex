use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use omnitrigger_sync::{
    Collection::{Basic, Gestures},
    Theme, WorkspaceData,
};
use serde_json::{json, Value};
use std::path::Path;

const ID: &str = "00000000-0000-0000-0000-000000000001";

pub(super) fn change() -> Value {
    let shape: Vec<_> = (0..32).map(|i| [-1000 + 2000 * i / 31, 0]).collect();
    json!({
        "base_revision": 0, "data": { "triggers": { (ID): {
            "held": [], "enabled": true, "message": "复制", "action": "copy",
            "activation": {"kind":"gesture","value":{"button":{"kind":"middle"},"shape":shape}}
        } } }
    })
}

pub(super) fn connect(store: &Store, subject: &str, number: u8) -> String {
    let hash = store::token_hash(&URL_SAFE_NO_PAD.encode([number; 32])).unwrap();
    let code = store.create_pair(&hash).unwrap().code;
    store
        .approve_alinko(code, subject, "测试", store::AlinkoProof::DeviceHash(&hash))
        .unwrap();
    hash
}

#[test]
fn gestures_reject_noncanonical_json_and_action_parameters() {
    let input: Commit = serde_json::from_value(change()).unwrap();
    assert!(Gestures.validate(&input.data).is_ok());
    for point in [
        json!([0.5, 0]),
        json!([1001, 0]),
        json!([0, -1001]),
        json!([0, 0, 0]),
    ] {
        let mut bad = change();
        bad["data"]["triggers"][ID]["activation"]["value"]["shape"][5] = point;
        assert!(serde_json::from_value::<Commit>(bad).is_err());
    }
    let mut short = change();
    short["data"]["triggers"][ID]["activation"]["value"]["shape"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(serde_json::from_value::<Commit>(short).is_err());
    let mut bad = change();
    bad["data"]["triggers"][ID]["command"] = json!("not-allowed");
    assert!(serde_json::from_value::<Commit>(bad).is_err());
}

#[test]
fn basic_and_gesture_writes_do_not_cross_accounts_or_revisions() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let first = connect(&store, "owner", 1);
    let second = connect(&store, "owner", 2);
    let other = connect(&store, "other", 3);
    let write: Commit = serde_json::from_value(change()).unwrap();
    let legacy = Commit {
        base_revision: 0,
        data: WorkspaceData {
            theme: Some(Theme::Dark),
            ..Default::default()
        },
    };
    assert_eq!(
        store.commit(&first, Basic, write.clone()),
        Err(Error::Invalid)
    );
    assert_eq!(
        store.commit(&first, Gestures, legacy.clone()),
        Err(Error::Invalid)
    );
    let (applied, current) = store.commit(&first, Gestures, write.clone()).unwrap();
    assert!(applied);
    assert_eq!(current.revision, 1);
    assert_eq!(current.data, write.data);
    assert_eq!(store.workspace(&other, Gestures).unwrap().revision, 0);
    assert_eq!(store.workspace(&second, Basic).unwrap().revision, 0);
    assert!(store.commit(&second, Basic, legacy.clone()).unwrap().0);
    assert_eq!(store.workspace(&second, Gestures).unwrap(), current);
    let retry = store.commit(&second, Gestures, write).unwrap();
    assert!(retry.0);
    assert_eq!(retry.1, current);

    let clear = Commit {
        base_revision: 0,
        data: WorkspaceData::default(),
    };
    let stale = store.commit(&second, Gestures, clear.clone()).unwrap();
    assert!(!stale.0);
    assert_eq!(stale.1, current);
    let deletion = Commit {
        base_revision: current.revision,
        ..clear
    };
    store.revoke(&second).unwrap();
    assert_eq!(store.workspace(&second, Gestures), Err(Error::Unauthorized));
    assert_eq!(
        store.commit(&second, Gestures, deletion.clone()),
        Err(Error::Unauthorized)
    );
    assert!(store.commit(&first, Gestures, deletion).unwrap().0);
    let after = store.workspace(&first, Gestures).unwrap();
    assert_eq!(after.revision, 2);
    assert_eq!(after.data, WorkspaceData::default());
    assert_eq!(store.workspace(&first, Basic).unwrap().data, legacy.data);
}

#[test]
fn simultaneous_gesture_commits_have_one_winner() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let first = connect(&store, "owner", 1);
    let second = connect(&store, "owner", 2);
    let left: Commit = serde_json::from_value(change()).unwrap();
    let mut right = left.clone();
    right.data.triggers.values_mut().next().unwrap().enabled = false;
    let start = std::sync::Barrier::new(2);
    let commit = |hash: &str, pending: Commit| {
        start.wait();
        store.commit(hash, Gestures, pending).unwrap()
    };
    let (a, b) = std::thread::scope(|scope| {
        let one = scope.spawn(|| commit(&first, left));
        let two = commit(&second, right);
        (one.join().unwrap(), two)
    });
    assert_ne!(a.0, b.0);
    assert_eq!(a.1, b.1);
    assert_eq!(a.1.revision, 1);
}

#[test]
fn gesture_header_distinguishes_empty_and_conflicting_responses_from_legacy() {
    for status in [StatusCode::OK, StatusCode::CONFLICT] {
        let snapshot = Snapshot {
            revision: 1,
            data: WorkspaceData::default(),
        };
        let reply = workspace_response(Gestures, status, snapshot.clone());
        assert_eq!(reply.status(), status);
        assert_eq!(reply.headers()["x-reflex-collection"], "gestures");
        let basic = workspace_response(Basic, status, snapshot);
        assert!(!basic.headers().contains_key("x-reflex-collection"));
    }
}
