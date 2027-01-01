use super::*;
use crate::{web_workspace, wheels::Wheels};
use serde_json::{json, Value};

fn layout() -> Value {
    json!({"version":8,"wheels":[{
        "id":"main","name":"常用","accent":"violet",
        "slots":[{"label":"编辑","action":{"kind":"edit_wheel"}}],
        "app_overrides":[{"process":"chrome.exe","slots":[
            {"label":"新标签页","position":{"ring":0,"sector":0,"sectors":8},
                "action":{"kind":"send_shortcut","keys":[162,84]}},
            {"label":"文件菜单","position":{"ring":1,"sector":9,"sectors":16,"half_step":true},
                "action":{"kind":"plugin","pluginId":"eaclip","actionId":"file-menu","actionVersion":1,"parameters":{}}},
            {"label":"刷新","position":{"ring":2,"sector":7,"sectors":8},
                "action":{"kind":"send_shortcut","keys":[116]}},
            {"label":"private-label","position":{"ring":2,"sector":5,"sectors":8},
                "action":{"kind":"command","program":"private.exe","args":["private-args"]}}
        ]}]
    }]})
}

fn config_view(device: &DeviceRoot) -> Value {
    let status = web::handle(&device.config(), json!({"op":"status"})).unwrap();
    web_workspace::local(
        &device.config(),
        json!({"op":"wheels", "accountKey":status["accountKey"]}),
    )
    .unwrap()
}

fn rename(device: &DeviceRoot, mut view: Value, ring: u64, label: &str) -> Result<Value, String> {
    let slots = view["file"]["wheels"][0]["app_overrides"][0]["slots"]
        .as_array_mut()
        .unwrap();
    let target = slots
        .iter_mut()
        .find(|s| s["position"]["ring"] == ring)
        .unwrap();
    target["label"] = json!(label);
    web_workspace::local(
        &device.config(),
        json!({
            "op":"saveWheels","accountKey":view["accountKey"],"revision":view["revision"],"file":view["file"]
        }),
    )
}

fn portable(device: &DeviceRoot) -> omnitrigger_sync::wheels::Data {
    wheel_projection::extract(&Wheels::load(&device.config()).unwrap()).unwrap()
}

#[test]
#[ignore = "仅在本机回环同步服务、临时配置和 Windows 测试凭据下运行"]
fn chrome_wheels_sync_across_devices_web_edits_conflicts_and_private_slots() {
    let endpoint = std::env::var("OMNITRIGGER_SYNC_TEST_ENDPOINT").unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let user = format!("test-{}", &Uuid::new_v4().simple().to_string()[..24]);
    let a = DeviceRoot::new();
    let b = DeviceRoot::new();
    let first = a.connect(&endpoint, &user, "register");
    let second = b.connect(&endpoint, &user, "login");
    let path = |d: &DeviceRoot| d.config().with_file_name("wheels.json");
    let initial = layout();
    std::fs::write(path(&a), initial.to_string()).unwrap();
    updated(&a, &first);
    updated(&b, &second);
    assert!(!path(&b).exists());
    let first = set_collection(&a.config(), &first, SyncScope::Wheels, true).unwrap();
    check_progress(&a, "wheels", "upload");
    let old_view = config_view(&a);
    assert_eq!(old_view["portable"], json!([true, true, true, true, false]));
    assert!(!old_view.to_string().contains("private.exe"));
    updated(&a, &first);
    updated(&b, &second);
    assert!(!path(&b).exists());
    let second = set_collection(&b.config(), &second, SyncScope::Wheels, true).unwrap();
    check_progress(&b, "wheels", "download");
    assert_eq!(
        web::handle(&b.config(), json!({"op":"status"})).unwrap()["wheelSync"],
        true
    );
    let result = sync(&b.config(), &second, None);
    assert!(matches!(result.result.unwrap(), SyncResult::Updated));
    assert!(result.changes.configuration);
    check_progress(&a, "wheels", "synced");
    check_progress(&b, "wheels", "synced");
    assert_eq!(portable(&a), portable(&b));
    let received = portable(&b);
    let slots = &received.wheels["main"].apps["chrome.exe"];
    assert_eq!(slots.len(), 3);
    assert!(slots[1].position.unwrap().half_step);
    assert_eq!(slots[1].position.unwrap().sector, 9);
    assert!(!std::fs::read_to_string(path(&b))
        .unwrap()
        .contains("private"));
    for device in [&a, &b] {
        let history = device.config().with_file_name("account-wheels.json");
        assert!(!std::fs::read_to_string(history)
            .unwrap()
            .contains("private"));
    }

    // 两端同时编辑不同方位，保留独立改动。过期网页不能覆盖收到的新布局。
    rename(&a, old_view.clone(), 0, "打开新页").unwrap();
    rename(&b, config_view(&b), 1, "文件操作").unwrap();
    updated(&a, &first);
    check_progress(&b, "wheels", "merge");
    updated(&b, &second);
    updated(&a, &first);
    assert!(rename(&a, old_view, 0, "过期").is_err());
    let merged = portable(&a);
    assert_eq!(merged, portable(&b));
    let slots = &merged.wheels["main"].apps["chrome.exe"];
    assert_eq!(slots[0].label, "打开新页");
    assert_eq!(slots[1].label, "文件操作");
    let disk: Value = serde_json::from_slice(&std::fs::read(path(&a)).unwrap()).unwrap();
    assert_eq!(
        disk["wheels"][0]["app_overrides"][0]["slots"][3],
        initial["wheels"][0]["app_overrides"][0]["slots"][3]
    );
    let stable = std::fs::read(path(&a)).unwrap();
    updated(&a, &first);
    assert_eq!(std::fs::read(path(&a)).unwrap(), stable);

    // 同位置冲突期间不落盘，旧选择不能替代对新修订的确认。
    rename(&a, config_view(&a), 2, "本机").unwrap();
    rename(&b, config_view(&b), 2, "云端").unwrap();
    updated(&b, &second);
    check_progress(&a, "wheels", "conflict");
    let current = std::fs::read(path(&a)).unwrap();
    let SyncResult::Conflict(review) = sync(&a.config(), &first, None).result.unwrap() else {
        panic!("同一方位应提示冲突");
    };
    assert_eq!(review.count(), 1);
    assert!(review.details().join("").contains("chrome"));
    assert_eq!(std::fs::read(path(&a)).unwrap(), current);
    rename(&b, config_view(&b), 2, "云端再次改名").unwrap();
    updated(&b, &second);
    let SyncResult::Conflict(fresh) =
        sync(&a.config(), &first, Some((review, ConflictChoice::Remote)))
            .result
            .unwrap()
    else {
        panic!("新修订不能沿用旧选择");
    };
    assert!(matches!(
        sync(&a.config(), &first, Some((fresh, ConflictChoice::Remote)))
            .result
            .unwrap(),
        SyncResult::Updated
    ));
    assert_eq!(portable(&a), portable(&b));
    let paused = set_collection(&a.config(), &first, SyncScope::Wheels, false).unwrap();
    check_progress(&a, "wheels", "off");
    let saved = std::fs::read(path(&a)).unwrap();
    std::fs::write(path(&b), br#"{"version":8,"wheels":[]}"#).unwrap();
    updated(&b, &second);
    updated(&a, &paused);
    assert_eq!(std::fs::read(path(&a)).unwrap(), saved);
    let resumed = set_collection(&a.config(), &paused, SyncScope::Wheels, true).unwrap();
    check_progress(&a, "wheels", "conflict");
    assert!(sync(&a.config(), &resumed, None).result.is_err());
    assert_eq!(std::fs::read(path(&a)).unwrap(), saved);

    // 新设备在云端清空之后首次加入，必须记住已清空的修订，不能额外创建内置轮盘。
    let c = DeviceRoot::new();
    let third = c.connect(&endpoint, &user, "login");
    let third = set_collection(&c.config(), &third, SyncScope::Wheels, true).unwrap();
    check_progress(&c, "wheels", "pending");
    updated(&c, &third);
    check_progress(&c, "wheels", "synced");
    let journal = std::fs::read(c.config().with_file_name("account-wheels.json")).unwrap();
    let snapshots: BTreeMap<String, omnitrigger_sync::wheels::Snapshot> =
        serde_json::from_slice(&journal).unwrap();
    let last = &snapshots[&account_key(&third)];
    assert!(last.revision > 0 && last.data.wheels.is_empty());
    assert!(!path(&c).exists());
}

#[test]
#[ignore = "只在内存中核对标准输入提供的桌面轮盘，不连接账号"]
fn offline_wheel_roundtrip_from_stdin() {
    let input = std::io::read_to_string(std::io::stdin()).unwrap();
    let original = Wheels::decode(&input).unwrap();
    let data = wheel_projection::extract(&original).unwrap();
    let bytes = serde_json::to_vec(&data).unwrap();
    let decoded = serde_json::from_slice(&bytes).unwrap();
    let restored = wheel_projection::restore(&original, &decoded).unwrap();
    assert!(original == restored);
    let mask = portable_slots(&original);
    let chrome: usize = data
        .wheels
        .values()
        .flat_map(|w| &w.apps)
        .filter(|(process, _)| process.eq_ignore_ascii_case("chrome.exe"))
        .map(|(_, slots)| slots.len())
        .sum();
    println!(
        "轮盘往返一致，{} 个槽位中 {} 个可同步，其中 Chrome 布局 {} 个。",
        mask.len(),
        mask.iter().filter(|&&v| v).count(),
        chrome
    );
}
