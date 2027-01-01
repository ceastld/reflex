use super::*;
use crate::{execution::CommandAction, settings::TriggerConfiguration};
use omnitrigger_core::{Activation, Button, ExcludedApplications};

mod wheels;

struct DeviceRoot(tempfile::TempDir);

impl Drop for DeviceRoot {
    fn drop(&mut self) {
        let config = self.config();
        if let Ok(Some(link)) = current(&config) {
            let _ = disconnect(&config, &link);
        }
    }
}

impl DeviceRoot {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn config(&self) -> PathBuf {
        self.0.path().join("bindings.json")
    }

    fn read(&self) -> TriggerConfiguration {
        settings::load_trigger_configuration(&self.config(), true).unwrap()
    }

    fn edit(&self, edit: impl FnOnce(&mut TriggerConfiguration)) {
        let previous = self.read();
        let mut next = self.read();
        edit(&mut next);
        settings::save_synced_configuration(
            &self.config(),
            &previous,
            &next.bindings,
            &next.excluded_applications,
        )
        .unwrap();
    }

    fn connect(&self, endpoint: &str, account: &str, operation: &str) -> Link {
        let pairing = begin(endpoint).unwrap();
        let config = self.config();
        assert_eq!(finish(&config, &pairing).unwrap(), None);
        let session = ureq::post(pairing.url.as_str())
            .send_form([
                ("account", account),
                ("password", "isolated local test credential"),
                ("operation", operation),
            ])
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();
        assert!(session.contains("已连接"));
        let link = finish(&config, &pairing).unwrap().unwrap();
        assert!(!link.enabled);
        let raw = std::fs::read_to_string(journal_path(&config)).unwrap();
        assert!(!raw.contains(&pairing.token));
        assert_eq!(current(&config).unwrap(), Some(link.clone()));
        set_collection(&config, &link, SyncScope::Basic, true).unwrap()
    }
}

fn updated(device: &DeviceRoot, link: &Link) {
    assert!(matches!(
        sync(&device.config(), link, None).result.unwrap(),
        SyncResult::Updated
    ));
}

fn check_progress(device: &DeviceRoot, collection: &str, expected: &str) {
    use serde_json::json;
    let config = device.config();
    let status = web::handle(&config, json!({"op":"status"})).unwrap();
    let request = json!({"op":"progress","accountKey":status["accountKey"]});
    assert_eq!(web::handle(&config, request).unwrap()[collection], expected);
}

#[test]
#[ignore = "在隔离目录中验证 Windows 凭据写入和本机浏览器回调"]
fn desktop_callback_saves_the_session_before_showing_success() {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    let device = DeviceRoot::new();
    let config = device.config();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let api = Api::new(&format!("http://{}", service.local_addr().unwrap())).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let pair = Uuid::new_v4();
    let token = "a".repeat(43);
    let code = "b".repeat(43);
    let pairing = Pairing {
        url: url::Url::parse(api.origin()).unwrap(),
        api,
        token: token.clone(),
        callback: Some(loopback::Loopback::new(listener, pair, addr.port())),
        expires: Instant::now() + Duration::from_secs(30),
    };
    assert!(finish(&config, &pairing).unwrap().is_none());
    assert!(current(&config).unwrap().is_none());
    let mut browser = TcpStream::connect(addr).unwrap();
    write!(
        browser,
        "GET /omnitrigger/login/{pair}?code={code} HTTP/1.1\r\nHost: {addr}\r\n\r\n"
    )
    .unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = service.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut bytes = [0; 1024];
        while !request.contains(&b'}') {
            let n = stream.read(&mut bytes).unwrap();
            assert!(n > 0 && request.len() < 8192);
            request.extend_from_slice(&bytes[..n]);
        }
        let text = std::str::from_utf8(&request).unwrap();
        assert!(text.starts_with("POST /v1/desktop/complete "));
        assert!(text.contains(&format!("Bearer {token}")));
        assert!(text.contains(&code) && text.contains(&pair.to_string()));
        let body = serde_json::to_string(&Account {
            id: Uuid::new_v4(),
            name: "测试账号".into(),
        })
        .unwrap();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let link = finish(&config, &pairing).unwrap().unwrap();
    server.join().unwrap();
    assert_eq!(link.account.name, "测试账号");
    assert!(!link.enabled);
    assert_eq!(current(&config).unwrap(), Some(link.clone()));
    let mut page = String::new();
    browser.read_to_string(&mut page).unwrap();
    assert!(page.contains("登录成功") && !page.contains("<form"));
    assert!(!page.contains(&pairing.token));
    drop(pairing);
    assert!(TcpStream::connect(addr).is_err());
    disconnect(&config, &link).unwrap();
    assert!(current(&config).unwrap().is_none());
}

#[test]
#[ignore = "需启动注册模式的本机同步服务和可用的 Windows 凭据管理器"]
fn two_local_profiles_sync_changes_conflicts_and_deletions() {
    let endpoint = std::env::var("OMNITRIGGER_SYNC_TEST_ENDPOINT").unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let user = format!(
        "test-{}",
        Uuid::new_v4().simple().to_string().get(..24).unwrap()
    );
    let first = DeviceRoot::new();
    let second = DeviceRoot::new();
    let first_link = first.connect(&endpoint, &user, "register");
    let second_link = second.connect(&endpoint, &user, "login");

    appearance::save(&first.config(), appearance::Mode::Dark).unwrap();
    updated(&first, &first_link);
    updated(&second, &second_link);
    assert_eq!(
        appearance::load(&second.config()).unwrap(),
        appearance::Mode::Dark
    );
    let theme_file = appearance::path_for(&first.config());
    let theme = std::fs::read(&theme_file).unwrap();
    std::fs::remove_file(&theme_file).unwrap();
    check_progress(&first, "basic", "error");
    assert!(sync(&first.config(), &first_link, None).result.is_err());
    assert!(!theme_file.exists());
    std::fs::write(&theme_file, theme).unwrap();
    let activation = first.read().bindings[0].spec.activation;
    let local_only = CommandAction {
        program: r"C:local-onlyprivate-action.exe".into(),
        args: Vec::new(),
        working_directory: None,
    };
    first.edit(|configuration| {
        configuration.bindings[0].message = "本机 A 的修改".into();
        let mut extra = configuration.bindings[0].clone();
        extra.spec.id = 500;
        extra.spec.activation = Activation::Press(Button::Key(0x7b));
        extra.action = settings::ActionSpec::Command(local_only.clone());
        configuration.bindings.push(extra);
    });
    second.edit(|configuration| {
        configuration.bindings[0].message = "本机 B 的修改".into();
        configuration.excluded_applications =
            ExcludedApplications::new(vec!["chat.exe".into()]).unwrap();
    });
    updated(&first, &first_link);
    let SyncResult::Conflict(review) = sync(&second.config(), &second_link, None).result.unwrap()
    else {
        panic!("应保留两端编辑");
    };
    assert!(matches!(
        &review, Review::Triggers(item) if matches!(item.conflicts.as_slice(), [Conflict::Trigger(_)])
    ));
    assert_eq!(second.read().bindings[0].message, "本机 B 的修改");
    let choice = Some((review, ConflictChoice::Remote));
    assert!(matches!(
        sync(&second.config(), &second_link, choice).result.unwrap(),
        SyncResult::Updated
    ));
    let second_config = second.read();
    assert_eq!(second_config.bindings[0].message, "本机 A 的修改");
    assert!(second_config
        .bindings
        .iter()
        .all(|binding| binding.spec.id != 500));
    updated(&first, &first_link);
    assert_eq!(first.read().excluded_applications.names(), ["chat"]);
    let original = std::fs::read(first.config()).unwrap();
    std::fs::remove_file(first.config()).unwrap();
    check_progress(&first, "basic", "error");
    assert!(sync(&first.config(), &first_link, None).result.is_err());
    assert!(!first.config().exists());
    check_progress(&second, "basic", "synced");
    std::fs::write(first.config(), original).unwrap();
    first.edit(|configuration| {
        configuration
            .bindings
            .retain(|binding| binding.spec.activation != activation);
    });
    updated(&first, &first_link);
    updated(&second, &second_link);
    assert!(second
        .read()
        .bindings
        .iter()
        .all(|binding| binding.spec.activation != activation));
    assert!(first
        .read()
        .bindings
        .iter()
        .any(|binding| { binding.action == settings::ActionSpec::Command(local_only.clone()) }));
    assert!(disconnect(&second.config(), &second_link).unwrap());
    assert_eq!(current(&second.config()).unwrap(), None);
    assert!(matches!(
        sync(&second.config(), &second_link, None).result,
        Err(Error::SignedOut)
    ));
}

#[test]
#[ignore = "需启动注册模式的本机同步服务和可用的 Windows 凭据管理器"]
fn web_exclusions_propagate_and_reject_outdated_or_paused_edits() {
    use crate::web_workspace;
    use serde_json::{json, Value};

    let endpoint = std::env::var("OMNITRIGGER_SYNC_TEST_ENDPOINT").unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let user = format!("test-{}", &Uuid::new_v4().simple().to_string()[..24]);
    let a = DeviceRoot::new();
    let b = DeviceRoot::new();
    let first = a.connect(&endpoint, &user, "register");
    let second = b.connect(&endpoint, &user, "login");
    updated(&a, &first);
    updated(&b, &second);
    let key = web::handle(&a.config(), json!({"op":"status"})).unwrap()["accountKey"].clone();
    let view = |device: &DeviceRoot| {
        web_workspace::local(
            &device.config(),
            json!({"op":"exclusions", "accountKey":key}),
        )
        .unwrap()
    };
    let edit = |device: &DeviceRoot, base: &Value, names: &[&str]| {
        web_workspace::local(
            &device.config(),
            json!({"op":"saveExclusions", "accountKey":key, "revision":base["revision"], "excluded":names}),
        )
    };
    let initial = view(&a);
    let saved = edit(&a, &initial, &["Chrome.exe", "记事本.exe"]).unwrap();
    assert_eq!(saved["excluded"], json!(["chrome", "记事本"]));
    assert_eq!(view(&a), saved);
    assert!(edit(&a, &initial, &[]).is_err());
    check_progress(&a, "basic", "upload");
    updated(&a, &first);
    check_progress(&b, "basic", "download");
    updated(&b, &second);
    let received = view(&b);
    assert_eq!(received["excluded"], saved["excluded"]);
    assert_eq!(b.read().excluded_applications.names(), ["chrome", "记事本"]);
    let cloud = web::handle(&b.config(), json!({"op":"read","accountKey":key})).unwrap();
    assert_eq!(cloud["excluded"], received["excluded"]);
    edit(&b, &received, &[]).unwrap();
    updated(&b, &second);
    updated(&a, &first);
    assert_eq!(view(&a)["excluded"], json!([]));
    let last = view(&a);
    assert!(
        web_workspace::local(&a.config(), json!({"op":"exclusions","accountKey":"other"})).is_err()
    );
    set_collection(&a.config(), &first, SyncScope::Basic, false).unwrap();
    assert!(edit(&a, &last, &["chrome"]).is_err());
    assert!(a.read().excluded_applications.names().is_empty());
}

#[test]
#[ignore = "需启动注册模式的本机同步服务和可用的 Windows 凭据管理器"]
fn gestures_opt_in_roundtrip_with_two_devices_and_web_edits() {
    use crate::settings::{ActionSpec, Binding};
    use crate::shortcut::ShortcutAction;
    use omnitrigger_core::{GestureDirection::*, GestureShape, MouseButton};
    use serde_json::json;

    let endpoint = std::env::var("OMNITRIGGER_SYNC_TEST_ENDPOINT").unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let user = format!("test-{}", &Uuid::new_v4().simple().to_string()[..24]);
    let a = DeviceRoot::new();
    let b = DeviceRoot::new();
    let basic = a.connect(&endpoint, &user, "register");
    let other = b.connect(&endpoint, &user, "login");
    let gestures = |d: &DeviceRoot| {
        d.read()
            .bindings
            .into_iter()
            .filter(is_portable_gesture)
            .collect::<Vec<_>>()
    };
    let change = |d: &DeviceRoot, link: &Link, enabled| {
        set_collection(&d.config(), link, SyncScope::Gestures, enabled).unwrap()
    };
    let gesture = |id, path: &[_], keys, name: &str| {
        let mut binding = settings::defaults().remove(0);
        binding.spec.held.clear();
        binding.spec.id = id;
        binding.spec.activation = Activation::Gesture {
            button: Button::Mouse(MouseButton::Middle),
            shape: GestureShape::from_directions(path).unwrap(),
        };
        binding.action = ActionSpec::SendShortcut(ShortcutAction::new(keys));
        binding.message = name.into();
        binding
    };
    let authored = [
        gesture(41, &[Left, Down, Right], vec![162, 67], "复制"),
        gesture(42, &[DownRight, UpRight], vec![162, 86], "粘贴"),
        gesture(43, &[Down, Right], vec![162, 86], "另一条粘贴"),
        gesture(44, &[Left, Up], vec![8], "退格"),
    ];
    a.edit(|c| c.bindings.extend_from_slice(&authored));
    updated(&a, &basic);
    updated(&b, &other);
    assert!(gestures(&b).is_empty());
    let first = change(&a, &basic, true);
    check_progress(&a, "gestures", "upload");
    updated(&a, &first);
    check_progress(&a, "gestures", "synced");
    updated(&b, &other);
    assert!(gestures(&b).is_empty());
    assert!(!std::fs::read_to_string(journal_path(&a.config()))
        .unwrap()
        .contains("另一条粘贴"));
    b.edit(|c| c.excluded_applications = ExcludedApplications::new(vec!["game".into()]).unwrap());
    updated(&b, &other);
    let second = change(&b, &other, true);
    check_progress(&b, "gestures", "download");
    updated(&b, &second);
    check_progress(&b, "gestures", "synced");
    let imported = gestures(&b);
    assert_eq!(imported.len(), 4);
    for original in &authored {
        let same = |item: &Binding| item.spec.activation == original.spec.activation;
        let found = imported.iter().find(|item| same(item)).unwrap();
        assert_eq!(found.action, original.action);
        assert_eq!(found.message, original.message);
    }
    // 已有基础修改待下载时，也不能先新建配置再把旧手势当成删除上传。
    let saved = std::fs::read(a.config()).unwrap();
    std::fs::remove_file(a.config()).unwrap();
    check_progress(&a, "gestures", "error");
    let failed = sync(&a.config(), &first, None);
    assert!(matches!(failed.result, Err(Error::Failed(reason)) if reason == MISSING_BINDINGS));
    assert!(!a.config().exists());
    check_progress(&b, "gestures", "synced");
    std::fs::write(a.config(), saved).unwrap();
    // 第二台在网页切换开关，编号和轨迹在两边都不可互换。
    let status = web::handle(&b.config(), json!({"op":"status"})).unwrap();
    assert_eq!(status["gestureSync"], true);
    let key = &status["accountKey"];
    let local = |input| crate::web_workspace::local(&b.config(), input).unwrap();
    let view = local(json!({"op":"bindings","accountKey":key}));
    let rows = view["rows"].as_array().unwrap();
    assert_eq!(
        rows.iter().filter(|r| r["portableGesture"] == true).count(),
        4
    );
    let copy = imported.iter().find(|item| item.message == "复制").unwrap();
    local(
        json!({"op":"saveBindings","accountKey":key,"revision":view["revision"],
        "enabled":{(copy.spec.id.to_string()):false}}),
    );
    check_progress(&b, "gestures", "upload");
    updated(&b, &second);
    check_progress(&a, "gestures", "download");
    updated(&a, &first);
    assert_eq!(a.read().excluded_applications.names(), ["game"]);
    assert!(
        !gestures(&a)
            .iter()
            .find(|item| item.spec.id == 41)
            .unwrap()
            .enabled
    );
    // 一台删除与另一台改名冲突，确认前保留修改，选择云端才删除。
    a.edit(|c| c.bindings.retain(|binding| binding.spec.id != 42));
    b.edit(|c| {
        c.bindings
            .iter_mut()
            .find(|x| x.message == "粘贴")
            .unwrap()
            .message = "本机修改".into()
    });
    updated(&a, &first);
    check_progress(&b, "gestures", "conflict");
    let SyncResult::Conflict(review) = sync(&b.config(), &second, None).result.unwrap() else {
        panic!("应提示手势删除冲突");
    };
    assert!(matches!(&review, Review::Triggers(item) if item.collection == Collection::Gestures));
    assert_eq!(gestures(&b).len(), 4);
    assert!(matches!(
        sync(&b.config(), &second, Some((review, ConflictChoice::Remote)))
            .result
            .unwrap(),
        SyncResult::Updated
    ));
    assert_eq!(gestures(&b).len(), 3);
    assert!(gestures(&b).iter().any(|item| item.message == "另一条粘贴"));
    let paused = change(&b, &second, false);
    check_progress(&b, "gestures", "off");
    a.edit(|c| c.bindings.retain(|binding| binding.spec.id != 44));
    updated(&a, &first);
    updated(&b, &paused);
    assert_eq!(gestures(&b).len(), 3);
    let resumed = change(&b, &paused, true);
    updated(&b, &resumed);
    assert_eq!(gestures(&b).len(), 2);
}
