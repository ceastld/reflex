use super::*;
use crate::{gesture_tests, wheel_tests, Store};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn request(scope: &str) -> Value {
    json!({
        "subject": "owner", "issued": now(), "nonce": Uuid::new_v4().simple().to_string(),
        "collection": scope,
    })
}

fn service() -> Service {
    let store = Store::open(Path::new(":memory:")).unwrap();
    store.init_website().unwrap();
    Service {
        store: Arc::new(store),
        alinko: None,
        allow_registration: false,
        login_workers: Arc::new(Semaphore::new(1)),
    }
}

fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
}

fn public_key() -> [u8; 32] {
    key().public_key().as_ref().try_into().unwrap()
}

fn sign(body: &[u8]) -> String {
    let sig = key().sign(&[CONTEXT, body].concat());
    URL_SAFE_NO_PAD.encode(sig)
}

async fn run(service: &Service, request: Value) -> (u16, Value) {
    let bytes = serde_json::to_vec(&request).unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(SIGNATURE, sign(&bytes).parse().unwrap());
    let state = State((service.clone(), public_key()));
    let result = handle(state, headers, bytes.into())
        .await
        .unwrap_or_else(axum::response::IntoResponse::into_response);
    let code = result.status().as_u16();
    let body = axum::body::to_bytes(result.into_body(), MAX_BODY_BYTES)
        .await
        .unwrap();
    (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn signed_web_and_desktop_use_the_same_revisions_and_conflicts() {
    let service = service();
    let hash = gesture_tests::connect(&service.store, "owner", 1);
    let other = gesture_tests::connect(&service.store, "different", 2);
    let basic = json!({"base_revision":0,"data":{"triggers":{},"theme":"dark","excluded_applications":["chrome"]}});
    for (scope, commit) in [
        ("workspace", basic),
        ("gestures", gesture_tests::change()),
        ("wheels", wheel_tests::sample()),
    ] {
        let mut write = request(scope);
        write["commit"] = commit;
        let (status, saved) = run(&service, write.clone()).await;
        assert_eq!(status, 200);
        assert_eq!(saved["revision"], 1);
        assert_eq!(run(&service, write).await.0, 401);
        let clear = if scope == "wheels" {
            assert_eq!(json!(service.store.wheels(&hash).unwrap()), saved);
            assert_eq!(service.store.wheels(&other).unwrap().revision, 0);
            let clear = wheels::Commit {
                base_revision: 1,
                data: Default::default(),
            };
            json!(service.store.commit_wheels(&hash, clear).unwrap().1)
        } else {
            let c = if scope == "gestures" {
                Collection::Gestures
            } else {
                Collection::Basic
            };
            assert_eq!(json!(service.store.workspace(&hash, c).unwrap()), saved);
            assert_eq!(service.store.workspace(&other, c).unwrap().revision, 0);
            let clear = Commit {
                base_revision: 1,
                data: Default::default(),
            };
            json!(service.store.commit(&hash, c, clear).unwrap().1)
        };
        assert_eq!(clear["revision"], 2);
        assert_eq!(run(&service, request(scope)).await, (200, clear.clone()));
        let mut stale = request(scope);
        stale["commit"] = json!({"base_revision":1,"data":saved["data"]});
        assert_eq!(run(&service, stale).await, (409, clear));
    }
}

#[tokio::test]
async fn website_rejects_bad_identities_timestamps_and_wrong_collections() {
    let service = service();
    let hash = gesture_tests::connect(&service.store, "owner", 1);
    let mut unknown = request("gestures");
    unknown["subject"] = json!("测试"); // 显示名不能代替账号主体
    assert_eq!(run(&service, unknown).await.0, 404);
    for time in [now() - 60, now() + 60, u64::MAX] {
        let mut req = request("wheels");
        req["issued"] = json!(time);
        assert_eq!(run(&service, req).await.0, 401);
    }
    for (field, value) in [
        ("subject", json!("")),
        ("nonce", json!("A".repeat(32))),
        ("account", json!("owner")),
        ("collection", json!("unknown")),
        ("commit", Value::Null),
        ("commit", wheel_tests::sample()),
        (
            "commit",
            json!({"base_revision":0,"data":{"triggers":{},"theme":"light"}}),
        ),
    ] {
        let mut invalid = request("gestures");
        invalid[field] = value;
        assert_eq!(run(&service, invalid).await.0, 400, "{field}");
    }
    assert_eq!(
        service
            .store
            .workspace(&hash, Collection::Gestures)
            .unwrap()
            .revision,
        0
    );
}

#[tokio::test]
async fn only_private_route_accepts_signed_bytes() {
    let service = service();
    gesture_tests::connect(&service.store, "owner", 1);
    let mut urls = Vec::new();
    let mut tasks = Vec::new();
    for app in [
        crate::router(service.clone()),
        router(service.clone(), public_key()),
    ] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        urls.push(format!("http://{}", listener.local_addr().unwrap()));
        tasks.push(tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap()
        }));
    }
    tokio::task::spawn_blocking(move || {
        let client: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(6)))
            .max_redirects(0)
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into();
        let body = request("workspace").to_string();
        let send = |root: &str, input: &str| {
            client
                .post(format!("{root}/internal/workspace"))
                .header(SIGNATURE, sign(body.as_bytes()))
                .send(input)
                .unwrap()
                .status()
                .as_u16()
        };
        assert_eq!(send(&urls[0], &body), 404);
        assert_eq!(
            client
                .get(format!("{}/v1/session", urls[1]))
                .call()
                .unwrap()
                .status()
                .as_u16(),
            404
        );
        assert_eq!(send(&urls[1], &format!("{body} ")), 401);
        assert_eq!(send(&urls[1], &body), 200);
        assert_eq!(send(&urls[1], &body), 401);
    })
    .await
    .unwrap();
    for server in tasks {
        server.abort();
    }
}
