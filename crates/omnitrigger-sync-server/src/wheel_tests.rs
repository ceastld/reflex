use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use omnitrigger_sync::{
    Collection::{Basic, Gestures},
    Theme, WorkspaceData,
};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

pub(super) fn sample() -> Value {
    json!({
        "base_revision": 0, "data": {"wheels": {"orbit": {
            "name": "常用", "accent": "mint",
            "slots": [{"label": "复制", "action": {"kind":"shortcut", "value": [162, 67]}}],
            "apps": {"chrome.exe": [
                {"label":"标签页", "position":{"ring":0,"sector":4,"sectors":8},
                    "action":{"kind":"browser","value":"new_tab"}},
                {"label":"菜单", "position":{"ring":1,"sector":9,"sectors":16,"half_step":true},
                    "action":{"kind":"eaclip","value":"file-menu"}}
            ]}
        }}}
    })
}

fn connect(store: &Store, subject: &str, number: u8) -> String {
    let hash = store::token_hash(&URL_SAFE_NO_PAD.encode([number; 32])).unwrap();
    let code = store.create_pair(&hash).unwrap().code;
    store
        .approve_alinko(
            code,
            subject,
            "测试账号",
            store::AlinkoProof::DeviceHash(&hash),
        )
        .unwrap();
    hash
}

#[test]
fn wheel_schema_and_validation_exclude_local_commands_and_invalid_layouts() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let hash = connect(&store, "owner", 1);
    assert!(serde_json::from_value::<Commit>(sample()).is_err());
    assert!(serde_json::from_value::<wheels::Commit>(json!({
        "base_revision":0,"data":{"triggers":{}}
    }))
    .is_err());
    let mut extra = sample();
    extra["data"]["wheels"]["orbit"]["slots"][0]["scene"] = json!("private");
    assert!(serde_json::from_value::<wheels::Commit>(extra).is_err());
    for bad in [
        json!({"kind":"command","value":"local.exe"}),
        json!({"kind":"script","value":"local.js"}),
        json!({"kind":"edit_wheel","value":{"script":"local.js"}}),
        json!({"kind":"eaclip","value":"file-menu","arguments":["private"]}),
        json!({"kind":"browser","value":"call"}),
        json!({"kind":"eaclip","value":"unknown"}),
        json!({"kind":"shortcut","value":[162,163,67]}),
    ] {
        let mut payload = sample();
        payload["data"]["wheels"]["orbit"]["apps"]["chrome.exe"][0]["action"] = bad;
        if let Ok(commit) = serde_json::from_value::<wheels::Commit>(payload) {
            assert_eq!(store.commit_wheels(&hash, commit), Err(Error::Invalid));
        }
    }
    let mut payload = sample();
    payload["data"]["wheels"]["orbit"]["apps"]["chrome.exe"][0]["position"]["sector"] = json!(8);
    let commit = serde_json::from_value(payload).unwrap();
    assert_eq!(store.commit_wheels(&hash, commit), Err(Error::Invalid));
    assert_eq!(store.wheels(&hash).unwrap().revision, 0);
}

#[test]
fn wheel_snapshots_do_not_cross_accounts_or_other_collections() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let first = connect(&store, "owner", 1);
    let second = connect(&store, "owner", 2);
    let other = connect(&store, "other", 3);
    let input: wheels::Commit = serde_json::from_value(sample()).unwrap();
    let (applied, saved) = store.commit_wheels(&first, input.clone()).unwrap();
    assert!(applied);
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.data, input.data);
    assert_eq!(store.wheels(&second).unwrap(), saved);
    assert_eq!(store.wheels(&other).unwrap().data, wheels::Data::default());
    assert_eq!(store.workspace(&second, Basic).unwrap().revision, 0);
    assert_eq!(store.workspace(&first, Gestures).unwrap().revision, 0);
    let legacy = Commit {
        base_revision: 0,
        data: WorkspaceData {
            theme: Some(Theme::Dark),
            ..Default::default()
        },
    };
    assert!(store.commit(&second, Basic, legacy.clone()).unwrap().0);
    assert_eq!(
        store.commit_wheels(&second, input).unwrap(),
        (true, saved.clone())
    );
    let clear = wheels::Commit {
        base_revision: saved.revision,
        data: wheels::Data::default(),
    };
    store.revoke(&second).unwrap();
    assert_eq!(store.wheels(&second), Err(Error::Unauthorized));
    assert_eq!(
        store.commit_wheels(&second, clear.clone()),
        Err(Error::Unauthorized)
    );
    let (applied, deleted) = store.commit_wheels(&first, clear).unwrap();
    assert!(applied);
    assert_eq!(deleted.revision, 2);
    assert!(deleted.data.wheels.is_empty());
    assert_eq!(store.workspace(&first, Basic).unwrap().data, legacy.data);
}

#[test]
fn concurrent_wheel_writes_have_one_winner_and_return_the_same_revision() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let first = connect(&store, "owner", 1);
    let second = connect(&store, "owner", 2);
    let left: wheels::Commit = serde_json::from_value(sample()).unwrap();
    let mut right = left.clone();
    right.data.wheels.get_mut("orbit").unwrap().name = "另一端".into();
    let barrier = std::sync::Barrier::new(2);
    let commit = |hash: &str, input| {
        barrier.wait();
        store.commit_wheels(hash, input).unwrap()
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
fn a_snapshot_over_the_client_limit_cannot_replace_the_last_valid_layout() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let hash = connect(&store, "owner", 1);
    let input: wheels::Commit = serde_json::from_value(sample()).unwrap();
    let saved = store.commit_wheels(&hash, input).unwrap().1;
    let slots: Vec<_> = (0..48)
        .map(|index| wheels::Slot {
            label: "手势".repeat(10),
            action: wheels::Action::EditWheel,
            position: Some(wheels::Position {
                ring: index / 16,
                sector: index % 16,
                sectors: 16,
                half_step: false,
            }),
        })
        .collect();
    let layout = wheels::Wheel {
        name: "测试".into(),
        accent: "amber".into(),
        apps: (0..32)
            .map(|n| (format!("app{n}.exe"), slots.clone()))
            .collect(),
        slots,
    };
    let input = wheels::Commit {
        base_revision: saved.revision,
        data: wheels::Data {
            wheels: (0..6)
                .map(|n| (format!("wheel{n}"), layout.clone()))
                .collect(),
        },
    };
    input.data.validate().unwrap();
    assert!(serde_json::to_vec(&input).unwrap().len() > MAX_BODY_BYTES);
    assert_eq!(store.commit_wheels(&hash, input), Err(Error::TooLarge));
    assert_eq!(store.wheels(&hash).unwrap(), saved);
}

#[tokio::test]
async fn wheel_http_route_authenticates_and_marks_reads_writes_and_conflicts() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    connect(&store, "owner", 1);
    let service = Service {
        store: Arc::new(store),
        alinko: None,
        allow_registration: false,
        login_workers: Arc::new(Semaphore::new(1)),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/wheels", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, router(service)).await.unwrap();
    });
    tokio::task::spawn_blocking(move || {
        let auth = format!("Bearer {}", URL_SAFE_NO_PAD.encode([1; 32]));
        let client: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .max_redirects(0)
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into();
        assert_eq!(
            client.get(url.as_str()).call().unwrap().status().as_u16(),
            401
        );
        let read = client
            .get(url.as_str())
            .header("Authorization", &auth)
            .call()
            .unwrap();
        assert_eq!(read.status().as_u16(), 200);
        assert_eq!(read.headers()["x-reflex-collection"], "wheels");
        let put = |body: Value| {
            client
                .put(url.as_str())
                .header("Authorization", &auth)
                .send_json(body)
                .unwrap()
        };
        let mut saved = put(sample());
        assert_eq!(saved.status().as_u16(), 200);
        assert_eq!(saved.headers()["x-reflex-collection"], "wheels");
        let mut stale = put(json!({"base_revision":0, "data":{"wheels":{}}}));
        assert_eq!(stale.status().as_u16(), 409);
        assert_eq!(stale.headers()["x-reflex-collection"], "wheels");
        assert_eq!(
            saved.body_mut().read_json::<wheels::Snapshot>().unwrap(),
            stale.body_mut().read_json::<wheels::Snapshot>().unwrap()
        );
    })
    .await
    .unwrap();
    server.abort();
}
