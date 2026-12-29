use super::*;
use crate::eaclip::page_link::Folder;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    time::Duration,
};

const URL: &str = "https://example.test/?page=1&private=test#part";
const TITLE: &str = "测试 \"页面\"";

#[test]
#[ignore = "只重放隔离宿主新建的合成目录和链接回执，使用环境变量 REFLEX_LINK_TEST_RPC"]
fn replay_synthetic_link_roundtrip() {
    let pairs: Vec<Value> =
        serde_json::from_str(&std::env::var("REFLEX_LINK_TEST_RPC").unwrap()).unwrap();
    let replay = |command: Request<'_>, index: usize| {
        let pair = &pairs[index];
        let id = pair["request"]["id"].as_str().unwrap();
        assert_eq!(command.envelope(id).unwrap(), pair["request"]);
        command.decode(id, pair["response"].clone()).unwrap()
    };
    let original = folders::parse(&replay(Request::Folders, 2)).unwrap();
    assert_eq!(original.len(), 2);
    assert_ne!(original[0].label, original[1].label);
    let mut inserted = Vec::new();
    for (index, folder) in [(3, None), (4, Some(&original[1]))] {
        let params = &pairs[index]["request"]["params"];
        let result = replay(
            Request::Save(Link {
                url: params["url"].as_str().unwrap(),
                title: params["title"].as_str().unwrap(),
                folder,
            }),
            index,
        );
        inserted.push(result["id"].clone());
    }
    let after = replay(Request::Folders, 5);
    assert_eq!(folders::parse(&after).unwrap(), original);
    assert!(after["orderedRootItems"]
        .as_array()
        .unwrap()
        .contains(&inserted[0]));
    assert_eq!(after["childrenById"][&original[1].id], json!([inserted[1]]));
}

fn sample(folder: Option<&Folder>) -> Request<'_> {
    Request::Save(Link {
        title: TITLE,
        url: URL,
        folder,
    })
}

fn reply() -> Value {
    json!({"id":"req","ok":true,"result":{"id":"abc","kind":"LinkClipItem",
        "isFolder":false,"linkTitle":TITLE,"linkUrl":URL,"parentId":"checked"}})
}

#[test]
fn link_and_folder_queries_use_fixed_parameters() {
    assert_eq!(
        Request::Folders.envelope("r").unwrap(),
        json!({"id":"r","method":"favor.tree.get","params":{}})
    );
    assert_eq!(
        sample(None).envelope("r").unwrap(),
        json!({"id":"r","method":"favor.link.add","params":{"title":TITLE,"url":URL}})
    );
    for id in ["root", "__cea:detached-orphans", "", "  ", " id"] {
        let folder = Folder {
            id: id.into(),
            label: "目录".into(),
        };
        assert!(sample(Some(&folder)).envelope("r").is_err());
    }
    let unsafe_link = |url| {
        Request::Save(Link {
            title: TITLE,
            url,
            folder: None,
        })
        .envelope("r")
    };
    for url in ["", "  ", "javascript:alert(1)", "https://x@y.test"] {
        assert!(unsafe_link(url).is_err());
    }
}

#[test]
fn one_success_requires_a_matching_typed_receipt_and_does_not_echo_errors() {
    let chosen = Folder {
        id: "checked".into(),
        label: "目录".into(),
    };
    let request = sample(Some(&chosen));
    assert!(request.decode("req", reply()).is_ok());
    for invalid in [json!(""), json!("  "), json!(17)] {
        let mut bad = reply();
        bad["result"]["id"] = invalid;
        assert_eq!(request.decode("req", bad).unwrap_err(), UNKNOWN);
    }
    for key in ["id", "ok", "result"] {
        let mut bad = reply();
        bad[key] = Value::Null;
        assert_eq!(request.decode("req", bad).unwrap_err(), UNKNOWN);
    }
    for key in ["kind", "isFolder", "parentId", "linkTitle", "linkUrl", "id"] {
        let mut bad = reply();
        bad["result"][key] = Value::Null;
        assert_eq!(request.decode("req", bad).unwrap_err(), UNKNOWN);
    }
    let bad = json!({"id":"req","ok":false,"error":{"message":URL}});
    assert_eq!(request.decode("req", bad).unwrap_err(), UNKNOWN);
}

pub(super) fn post_once(
    request: Request<'_>,
    status: u16,
    respond: impl FnOnce(Value) -> Value + Send + 'static,
) -> Result<Value, String> {
    request.envelope("test")?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let endpoint = format!("http://{}/api/rpc", listener.local_addr().unwrap());
    let redirect = endpoint.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut header = String::new();
        while !header.ends_with("\r\n\r\n") {
            assert!(reader.read_line(&mut header).unwrap() > 0 && header.len() < 8192);
        }
        assert!(header.starts_with("POST /api/rpc "));
        let sent = serde_json::Deserializer::from_reader(reader)
            .into_iter::<Value>()
            .next()
            .unwrap()
            .unwrap();
        let body = respond(sent).to_string();
        write!(stream,"HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nLocation: {redirect}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        listener
    });
    let result = request.post(&crate::eaclip::client(), &endpoint);
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    result
}

#[test]
fn loopback_submit_never_replays_an_uncertain_save_or_follows_a_redirect() {
    for status in [200, 307, 403, 500] {
        let folder = Folder {
            id: "checked".into(),
            label: "不发送目录名".into(),
        };
        let result = post_once(sample(Some(&folder)), status, |sent| {
            assert_eq!(sent["method"], "favor.link.add");
            assert_eq!(
                sent["params"],
                json!({"title":TITLE,"url":URL,"parentId":"checked"})
            );
            let mut response = reply();
            response["id"] = sent["id"].clone();
            response
        });
        match status {
            200 => assert!(result.is_ok()),
            403 => assert_eq!(result.unwrap_err(), ACCESS_DENIED),
            _ => assert_eq!(result.unwrap_err(), UNKNOWN),
        }
    }
}
