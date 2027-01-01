//! Windows 上运行 cargo test --locked -p omnitrigger-app web_account_roundtrip -- --ignored
//! 仅连接回环模拟服务。凭据名由临时目录、随机账号和本机随机端口共同隔离。
use super::{snapshot, Account, ID};
use crate::{
    appearance, settings,
    sync_client::{self, credentials, web, Api, Link, Pairing, SyncResult, SyncScope},
};
use omnitrigger_core::ExcludedApplications;
use omnitrigger_sync::{Commit, Snapshot};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

struct TestCredential(String);

impl Drop for TestCredential {
    fn drop(&mut self) {
        let _ = credentials::remove(&self.0);
    }
}

fn respond(mut socket: TcpStream, account: &Mutex<Option<Account>>, cloud: &mut Snapshot) {
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut input = BufReader::new((&socket).take(64 * 1024));
    let mut lines = input.by_ref().lines().map(Result::unwrap);
    let route = lines.next().unwrap();
    let mut authenticated = false;
    let mut length = None;
    for line in lines.take_while(|line| !line.is_empty()) {
        let (key, value) = line.split_once(':').unwrap();
        if key.eq_ignore_ascii_case("authorization") {
            authenticated = value.trim() == format!("Bearer {}", "t".repeat(43));
        }
        if key.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<u64>().unwrap());
        }
    }
    assert!(authenticated);
    let user = account.lock().unwrap();
    let (status, body) = match route.as_str() {
        "GET /v1/session HTTP/1.1" => match user.as_ref() {
            Some(user) => ("200 OK", json!(user)),
            None => ("401 Unauthorized", json!({})),
        },
        "GET /v1/workspace HTTP/1.1" => ("200 OK", json!(cloud)),
        "GET /v1/wheels HTTP/1.1" => ("404 Not Found", json!({})),
        // 模拟旧服务由通用路径兜底，缺少手势能力标识时客户端必须拒绝。
        "GET /v1/gestures HTTP/1.1" => (
            "200 OK",
            json!(Snapshot {
                revision: 0,
                data: Default::default()
            }),
        ),
        "PUT /v1/workspace HTTP/1.1" => {
            let commit: Commit = serde_json::from_reader(input.take(length.unwrap())).unwrap();
            assert_eq!(commit.base_revision, cloud.revision);
            commit.data.validate().unwrap();
            cloud.revision += 1;
            cloud.data = commit.data;
            ("200 OK", json!(cloud))
        }
        _ => panic!("意外的测试请求 {route}"),
    };
    let body = body.to_string();
    write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

fn progress(config: &Path, key: &Value) -> Result<Value, String> {
    // 核对进度不能修改本机配置、推进同步基线或新建未启用集合的记录。
    let files = || {
        [
            config.to_path_buf(),
            appearance::path_for(config),
            config.with_file_name("wheels.json"),
            sync_client::journal_path(config),
            config.with_file_name("account-gestures.json"),
            config.with_file_name("account-wheels.json"),
        ]
        .map(|path| match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => panic!("无法读取测试配置：{error}"),
        })
    };
    let before = files();
    let result = web::handle(config, json!({"op":"progress","accountKey":key}));
    assert_eq!(files(), before);
    result
}

fn check_progress(config: &Path, key: &Value, basic: &str, optional: &str) {
    assert_eq!(
        progress(config, key).unwrap(),
        json!({"accountKey":key,"basic":basic,"gestures":optional,"wheels":optional})
    );
}

fn check_service_downgrade(config: &Path, key: &Value, link: &Link) {
    // 模拟已开启两项的设备连接回旧版服务，基础配置仍应独立可用。
    let path = sync_client::journal_path(config);
    let mut journal = sync_client::Journal::read(&path).unwrap();
    journal.active = Some(Link {
        gestures: true,
        wheels: true,
        ..link.clone()
    });
    journal.save(&path).unwrap();
    check_progress(config, key, "synced", "unsupported");
    journal.active = Some(link.clone());
    journal.save(&path).unwrap();
}

fn round_trip(config: &Path, endpoint: &str, account: &Mutex<Option<Account>>) {
    let pairing = Pairing {
        api: Api::new(endpoint).unwrap(),
        url: endpoint.parse().unwrap(),
        callback: None,
        token: "t".repeat(43),
        expires: Instant::now() + Duration::from_secs(60),
    };
    let link = sync_client::finish(config, &pairing).unwrap().unwrap();
    let status = || web::handle(config, json!({"op":"status"})).unwrap();
    assert_eq!(status()["state"], "paused");
    let key = status()["accountKey"].clone();
    assert!(progress(config, &key).is_err());
    let link = sync_client::set_collection(config, &link, SyncScope::Basic, true).unwrap();
    assert_eq!(
        progress(config, &json!("0".repeat(64))).unwrap_err(),
        web::CHANGED
    );
    let error = sync_client::set_collection(config, &link, SyncScope::Gestures, true).unwrap_err();
    assert!(error.message().contains("尚未支持手势同步"));
    assert_eq!(status()["gestureSync"], false);
    let error = sync_client::set_collection(config, &link, SyncScope::Wheels, true).unwrap_err();
    assert!(error.message().contains("尚未支持轮盘同步"));
    assert_eq!(status()["wheelSync"], false);
    let sync = || {
        let report = sync_client::sync(config, &link, None);
        assert!(matches!(report.result.unwrap(), SyncResult::Updated));
        report.changes
    };
    assert!(sync().configuration);
    let check = |basic| check_progress(config, &key, basic, "off");
    check("synced");
    check_service_downgrade(config, &key, &link);
    let read = || web::handle(config, json!({"op":"read","accountKey":key})).unwrap();
    let before = read();
    assert_eq!(before["revision"], "1");
    assert_eq!(before["triggers"][0]["id"], ID.to_string());
    assert_eq!(before["triggers"][0]["enabled"], true);
    let disk = std::fs::read(config).unwrap();
    let mut save = json!({
        "op":"save", "accountKey": key, "revision":before["revision"],
        "theme":"dark", "excluded":["Chrome.exe"], "enabled":{(ID.to_string()):false},
    });
    let saved = web::handle(config, save.clone()).unwrap();
    assert_eq!(saved["revision"], "2");
    assert_eq!(saved["triggers"][0]["enabled"], false);
    check("download");
    assert_eq!(std::fs::read(config).unwrap(), disk);
    assert_eq!(appearance::load(config).unwrap(), appearance::Mode::System);
    assert_eq!(web::handle(config, save.clone()).unwrap_err(), web::STALE);

    let changes = sync();
    assert!(changes.configuration && changes.theme);
    let local = settings::load_trigger_configuration(config, false).unwrap();
    assert_eq!(local.excluded_applications.names(), ["chrome"]);
    assert_eq!(appearance::load(config).unwrap(), appearance::Mode::Dark);
    assert_eq!(local.bindings.len(), 1);
    assert!(!local.bindings[0].enabled);
    assert_eq!(local.bindings[0].message, "快速打开");
    assert_eq!(read(), saved);
    check("synced");

    // 网页本机列表修改同一条绑定，下一次桌面对账把开关带回原账号。
    let bindings = json!({"op":"bindings","accountKey":key});
    let view = crate::web_workspace::local(config, bindings.clone()).unwrap();
    let row = &view["rows"][0];
    assert_eq!(row["enabled"], false);
    assert_eq!(row["editable"], true);
    let edit = json!({
        "op":"saveBindings","accountKey":key,"revision":view["revision"],
        "enabled":{(row["id"].as_str().unwrap()):true}
    });
    let next = crate::web_workspace::local(config, edit.clone()).unwrap();
    assert_eq!(next["rows"][0]["enabled"], true);
    assert_ne!(next["revision"], view["revision"]);
    assert!(crate::web_workspace::local(config, edit).is_err());
    assert_eq!(read(), saved);
    check("upload");
    sync();
    let latest = read();
    assert_eq!(latest["triggers"][0]["id"], ID.to_string());
    assert_eq!(latest["triggers"][0]["enabled"], true);
    assert_eq!(latest["revision"], "3");
    check("synced");

    // 云端只改主题，本机先改名单，再改同一主题。预览不能替用户提交或选边。
    save["revision"] = latest["revision"].clone();
    save["theme"] = json!("light");
    save["enabled"] = json!({});
    let changed = web::handle(config, save.clone()).unwrap();
    assert_eq!(changed["revision"], "4");
    let excluded = &local.excluded_applications;
    let empty = ExcludedApplications::default();
    settings::save_excluded_applications(config, excluded, &empty).unwrap();
    check("merge");
    settings::save_excluded_applications(config, &empty, excluded).unwrap();
    appearance::save(config, appearance::Mode::System).unwrap();
    check("conflict");
    appearance::save(config, appearance::Mode::Light).unwrap();
    check("pending");
    sync();
    check("synced");
    assert_eq!(read(), changed);

    // 使用当前修订和真正有变化的内容，确保拒绝源自账号校验。
    save["revision"] = changed["revision"].clone();
    save["theme"] = json!("dark");
    account.lock().unwrap().as_mut().unwrap().id = Uuid::new_v4();
    assert_eq!(progress(config, &key).unwrap_err(), web::CHANGED);
    assert_eq!(
        crate::web_workspace::local(config, bindings.clone()).unwrap_err(),
        web::CHANGED
    );
    assert_eq!(web::handle(config, save.clone()).unwrap_err(), web::CHANGED);
    *account.lock().unwrap() = None;
    assert_eq!(
        progress(config, &key).unwrap_err(),
        web::ApiError::Unauthorized.message()
    );
    assert!(crate::web_workspace::local(config, bindings).is_err());
    assert_eq!(
        web::handle(config, save).unwrap_err(),
        web::ApiError::Unauthorized.message()
    );
}

#[test]
#[ignore = "仅在 Windows 本机使用临时凭据和回环同步服务"]
fn web_account_roundtrip() {
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        assert!(
            std::env::var_os(name).is_none(),
            "请在无网络代理的隔离进程中运行此测试。"
        );
    }
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("bindings.json");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let link = Link {
        endpoint: format!("http://{}/", listener.local_addr().unwrap()),
        account: Account {
            id: Uuid::new_v4(),
            name: "临时账号".into(),
        },
        enabled: false,
        gestures: false,
        wheels: false,
    };
    let key = sync_client::credential_key(&config, &link).unwrap();
    assert!(credentials::read(&key).unwrap().is_none());
    let cleanup = TestCredential(key.clone());
    let account = Mutex::new(Some(link.account));
    let mut cloud = snapshot();
    cloud.revision = 1;
    cloud.data.excluded_applications = Some(vec![]);
    thread::scope(|scope| {
        let client = scope.spawn(|| round_trip(&config, &link.endpoint, &account));
        while !client.is_finished() {
            match listener.accept() {
                Ok((socket, peer)) => {
                    assert!(peer.ip().is_loopback());
                    respond(socket, &account, &mut cloud);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(error) => panic!("本机模拟服务无法接收请求：{error}"),
            }
        }
    });
    assert_eq!(cloud.revision, 4);
    assert_eq!(cloud.data.theme, Some(omnitrigger_sync::Theme::Light));
    drop(cleanup);
    assert!(credentials::read(&key).unwrap().is_none());
}
