//! 使用独立的命名管道和合成扩展，验证真实连接器协议，不连接用户的浏览器。
use super::*;
use crate::browser_connector::{runtime_root, state_path, Snapshot, CONNECTOR_VERSION};
use omnitrigger_browser::{broker, framing, platform};

fn install_fixture(config: &Path, pipe: &str) {
    let runtime = runtime_root(config).join(CONNECTOR_VERSION);
    std::fs::create_dir_all(&runtime).unwrap();
    let snapshot = Snapshot {
        enabled: true,
        registered: true,
        installed: true,
        extension_id: "abcdefghijklmnopabcdefghijklmnop".into(),
        version: CONNECTOR_VERSION.into(),
        cli_path: runtime.join("omnitrigger-browser.exe"),
        ..Default::default()
    };
    std::fs::write(&snapshot.cli_path, []).unwrap();
    std::fs::write(runtime.join("omnitrigger-browser-host.exe"), []).unwrap();
    std::fs::write(state_path(config), serde_json::to_vec(&snapshot).unwrap()).unwrap();
    std::fs::write(
        runtime.join("connection.json"),
        json!({"pipe":pipe,"extension_ids":[snapshot.extension_id]}).to_string(),
    )
    .unwrap();
    assert_eq!(super::super::connector_endpoint(config).unwrap(), pipe);
}

async fn connect_extension(pipe: &str) -> platform::Client {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut extension = loop {
        match platform::connect(pipe).await {
            Ok(stream) => break stream,
            Err(error) if Instant::now() < deadline && error.raw_os_error() == Some(2) => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(error) => panic!("隔离测试桥接启动失败：{error}"),
        }
    };
    framing::write(
        &mut extension,
        &json!({
            "v":1, "type":"hello", "role":"extension", "name":"合成浏览器",
            "browser_instance_id":"work", "session_id":"session-work",
            "capabilities":{"methods":["windows.getAll","windows.get","tabs.query","windows.create"]}
        }),
    )
    .await
    .unwrap();
    assert_eq!(framing::read(&mut extension).await.unwrap()["ok"], true);
    extension
}

#[test]
fn creates_incognito_window_through_bound_bridge_without_returning_url() {
    check_bound_bridge(false);
}

#[test]
fn original_window_lost_after_final_query_blocks_creation_before_dispatch() {
    check_bound_bridge(true);
}

fn check_bound_bridge(lose_foreground: bool) {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("bindings.json");
    let pipe = format!(r"\\.\pipe\omnitrigger-incognito-{}", uuid::Uuid::new_v4());
    install_fixture(&config, &pipe);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let endpoint = pipe.clone();
        let bridge = tokio::spawn(async move { broker::serve(&endpoint).await });
        let result = tokio::time::timeout(Duration::from_secs(15), async {
            let mut extension = connect_extension(&pipe).await;
            let foreground = std::sync::Arc::new(AtomicBool::new(true));
            let ready = foreground.clone();
            let mut work = tokio::task::spawn_blocking(move || {
                open_with(&config, None, || ready.load(Ordering::Acquire))
            });
            let url = "https://example.test/article?q=synthetic#section";
            let window = json!({"id":3,"type":"normal","incognito":false,"focused":true});
            let tabs = json!([{"id":9,"windowId":3,"active":true,"incognito":false,"url":url}]);
            let query = json!([{"windowId":3,"active":true}]);
            let create = json!([{"url":url,"incognito":true,"focused":true,"type":"normal"}]);
            let created = json!({"id":11,"type":"normal","incognito":true,"focused":true});
            let mut reads = 0;
            for (method, args, value) in [
                (
                    "windows.getAll",
                    json!([{"windowTypes":["normal"]}]),
                    json!([window]),
                ),
                ("tabs.query", query.clone(), tabs.clone()),
                ("windows.get", json!([3]), window),
                ("tabs.query", query, tabs),
                ("windows.create", create, created),
            ] {
                if lose_foreground && method == "windows.create" {
                    let outcome = tokio::select! {
                        result = &mut work => result.unwrap(),
                        unexpected = framing::read(&mut extension) => panic!("不应有写请求 {unexpected:?}"),
                    };
                    let error = outcome.unwrap_err();
                    assert_eq!(error.code, "target_changed");
                    assert_eq!(error.effect_state.as_deref(), Some("not_started"));
                    return;
                }
                let call = framing::read(&mut extension).await.unwrap();
                assert_eq!(call["type"], "call");
                assert_eq!(call["browser_instance_id"], "work");
                assert_eq!(call["session_id"], "session-work");
                assert_eq!(call["method"], method);
                assert_eq!(call["args"], args);
                if method == "tabs.query" {
                    reads += 1;
                    if lose_foreground && reads == 2 {
                        foreground.store(false, Ordering::Release);
                    }
                }
                framing::write(
                    &mut extension,
                    &json!({
                        "v":1,"type":"result","id":call["id"],"session_id":"session-work",
                        "ok":true,"has_value":true,"value":value
                    }),
                )
                .await
                .unwrap();
            }
            let (output, message) = work.await.unwrap().unwrap();
            assert_eq!(
                output,
                json!({"status":"completed","disposition":"created"})
            );
            assert!(!message.contains("example.test"));
        })
        .await;
        bridge.abort();
        let _ = bridge.await;
        result.expect("无痕窗口桥接测试超时");
    });
}
