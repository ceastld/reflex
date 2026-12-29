use super::{
    paths::{save, UNCERTAIN},
    tests::post_once,
    Folder, Request, NOT_READY,
};
use serde_json::{json, Value};

const FILE: &str = r"D:\fixture\示例 1.txt";
const DIR: &str = r"D:\fixture\dir";
const A: &str = "da16ab6c6aa84ca58a8f14178507cead";
const B: &str = "974dc7c9c38e4211b9cc4f547699e113";
const TYPES: &[bool] = &[false, true];

#[test]
#[ignore = "重放隔离宿主对合成文件和目录的回执，需提供 REFLEX_FILES_TEST_RPC"]
fn replay_synthetic_path_roundtrip() {
    let pairs: Vec<Value> =
        serde_json::from_str(&std::env::var("REFLEX_FILES_TEST_RPC").unwrap()).unwrap();
    assert_eq!(pairs.len(), 5);
    let folder = Folder {
        id: pairs[0]["response"]["result"]["id"]
            .as_str()
            .unwrap()
            .into(),
        label: "测试文件夹".into(),
    };
    for (index, destination) in [(1, None), (3, Some(&folder))] {
        let paths: Vec<String> =
            serde_json::from_value(pairs[index]["request"]["params"]["paths"].clone()).unwrap();
        let mut replies = pairs[index..index + 2].iter();
        save(&paths, TYPES, destination, |request| {
            let pair = replies.next().unwrap();
            let id = pair["request"]["id"].as_str().unwrap();
            assert_eq!(request.envelope(id).unwrap(), pair["request"]);
            request.decode(id, pair["response"].clone())
        })
        .unwrap();
        assert_eq!(replies.len(), 0);
    }
}

fn paths() -> [String; 2] {
    [FILE.into(), DIR.into()]
}

fn receipt() -> Value {
    json!({"ok":true, "count":2, "createdIds":[A, B]})
}

fn rows(parent: &str) -> Value {
    json!([
        {"id":A, "kind":"File", "isFolder":false, "parentId":parent, "fileCount":1, "filePaths":[FILE]},
        {"id":B, "kind":"Directory", "isFolder":false, "parentId":parent, "fileCount":1, "filePaths":[DIR]}
    ])
}

#[test]
fn loopback_adds_paths_once_then_checks_only_created_ids() {
    let folder = Folder {
        id: "checked".into(),
        label: "不发送目录名".into(),
    };
    for (parent, save_status, read_status) in [
        ("", 200, 200),
        ("checked", 200, 200),
        ("", 307, 200),
        ("", 200, 403),
    ] {
        let mut calls = 0;
        let chosen = (!parent.is_empty()).then_some(&folder);
        let result = save(&paths(), TYPES, chosen, |request| {
            calls += 1;
            match calls {
                1 => post_once(request, save_status, move |sent| {
                    let mut params = json!({"paths":[FILE, DIR]});
                    if !parent.is_empty() {
                        params["parentId"] = json!(parent);
                    }
                    assert_eq!(sent["method"], "favor.paths.add");
                    assert_eq!(sent["params"], params);
                    json!({"id":sent["id"], "ok":true, "result":receipt()})
                }),
                2 => post_once(request, read_status, move |sent| {
                    assert_eq!(sent["method"], "favor.item.getByIds");
                    assert_eq!(sent["params"], json!({"ids":[A, B]}));
                    json!({"id":sent["id"], "ok":true, "result":rows(parent)})
                }),
                _ => panic!("不应重试"),
            }
        });
        assert_eq!(calls, if save_status == 200 { 2 } else { 1 });
        if save_status == 200 && read_status == 200 {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err(), UNCERTAIN);
        }
    }
}

#[test]
fn changed_types_stop_the_write_after_readiness_check() {
    let result = save(&paths(), TYPES, None, |request| {
        let Request::SaveFiles(batch) = request else {
            panic!()
        };
        batch.recheck(|original| {
            assert_eq!(original, paths());
            Ok(vec![false, false])
        })?;
        panic!("文件类型已变化，不应提交")
    });
    assert!(result.unwrap_err().contains("未提交"));
    assert!(save(&paths(), &[false], None, |_| panic!()).is_err());
    assert!(save(&[], &[], None, |_| panic!()).is_err());
}

#[test]
fn uncertain_or_invalid_receipts_never_trigger_readback_or_retry() {
    for (field, bad) in [
        ("ok", json!(false)),
        ("count", json!(1)),
        ("count", json!("2")),
        ("createdIds", json!([A])),
        ("createdIds", json!([A, B, A])),
        ("createdIds", json!([A, A])),
        ("createdIds", json!([A, "private"])),
        ("createdIds", json!([A, "00000000000000000000000000000000"])),
        ("createdIds", json!([A, null])),
    ] {
        let mut calls = 0;
        let result = save(&paths(), TYPES, None, |_| {
            calls += 1;
            let mut response = receipt();
            response[field] = bad.clone();
            Ok(response)
        });
        assert_eq!(result.unwrap_err(), UNCERTAIN);
        assert_eq!(calls, 1);
    }
}

#[test]
fn readback_requires_the_same_order_parent_type_and_single_exact_path() {
    let verify = |read: Result<Value, String>| {
        let mut calls = 0;
        let result = save(&paths(), TYPES, None, |_| {
            calls += 1;
            match calls {
                1 => Ok(receipt()),
                2 => read.clone(),
                _ => panic!("不应重试"),
            }
        });
        assert_eq!(result.unwrap_err(), UNCERTAIN);
        assert_eq!(calls, 2);
    };
    verify(Err(NOT_READY.into()));
    verify(Err("private".into()));
    verify(Ok(json!([rows("")[0]])));
    verify(Ok(json!([rows("")[1], rows("")[0]])));
    for (field, bad) in [
        ("id", json!(A)),
        ("kind", json!("Text")),
        ("kind", json!("File")),
        ("kind", json!("FileClipItem")),
        ("isFolder", json!(true)),
        ("parentId", json!("another")),
        ("fileCount", json!(2)),
        ("filePaths", json!([FILE])),
        ("filePaths", json!([DIR, FILE])),
        ("filePaths", json!([DIR.to_uppercase()])),
    ] {
        let mut items = rows("");
        items[1][field] = bad;
        verify(Ok(items));
    }
}
