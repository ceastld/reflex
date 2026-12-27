use super::*;
use crate::browser_actions::{BrowserAction, BrowserCommand, BrowserExecutor, Reservations};

const URL: &str = "https://example.test/a?q=private&n=2#section";
const PRIVATE: &str = "private";

fn source() -> Value {
    json!({"id":1,"type":"normal","incognito":false,"focused":true})
}

fn destination() -> Value {
    json!({"id":2,"type":"normal","incognito":true,"focused":false})
}

struct Fixture {
    windows: Value,
    profiles: Value,
    calls: Vec<Value>,
}

impl Fixture {
    fn new(windows: Value) -> Self {
        Self {
            windows,
            profiles: json!([{"browser_instance_id":"work","session_id":"binding"}]),
            calls: Vec::new(),
        }
    }

    fn writes(&self) -> Vec<&Value> {
        self.calls
            .iter()
            .filter(|f| {
                matches!(
                    f["method"].as_str(),
                    Some("tabs.create" | "windows.create" | "windows.update")
                )
            })
            .collect()
    }

    fn run(
        &mut self,
        requested: Option<&str>,
        alter: impl FnMut(&str, &mut Value) -> Result<(), ActionError>,
    ) -> Result<Receipt, Fault> {
        self.run_mode(Mode::Incognito(requested), alter)
    }

    fn run_mode(
        &mut self,
        mode: Mode<'_>,
        mut alter: impl FnMut(&str, &mut Value) -> Result<(), ActionError>,
    ) -> Result<Receipt, Fault> {
        let result = perform(mode, &mut |operation, params| {
            if operation == "browser.profiles" {
                return Ok(self.profiles.clone());
            }
            assert_eq!(operation, "browser.call");
            let method = params["method"].as_str().unwrap();
            let args = &params["args"];
            let options = &params["options"];
            self.calls.push(params.clone());
            if options["profile"] == "other" {
                assert_eq!(method, "windows.getAll");
                assert_eq!(
                    options,
                    &json!({"profile":"other","expectedSessionId":"idle"})
                );
                return Ok(json!({"has_value":true, "value":[]}));
            }
            assert_eq!(
                options,
                &json!({"profile":"work","expectedSessionId":"binding"})
            );
            let value = match method {
                "windows.getAll" => {
                    assert_eq!(args, &json!([{"windowTypes":["normal"]}]));
                    self.windows.clone()
                }
                "tabs.query" => {
                    assert_eq!(args, &json!([{"windowId":1, "active":true}]));
                    json!([{"id":3,"windowId":1,"active":true,"incognito":false,"url":URL}])
                }
                "windows.get" => self
                    .windows
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|w| w["id"] == args[0])
                    .unwrap()
                    .clone(),
                "windows.create" | "windows.update" => {
                    json!({"id":2,"incognito":true,"focused":true,"type":"normal","tabs":[{"url":URL}]})
                }
                "tabs.create" if matches!(mode, Mode::Blank) => {
                    assert_eq!(
                        args,
                        &json!([{"windowId":1, "url":"about:blank","active":true}])
                    );
                    json!({"id":4,"windowId":1,"active":true,"incognito":false})
                }
                "tabs.create" => {
                    json!({"id":4,"windowId":2,"active":true,"incognito":true,"url":URL})
                }
                _ => panic!("意外方法 {method}"),
            };
            let mut reply = json!({"has_value":true,"value":value});
            alter(method, &mut reply)?;
            Ok(reply)
        });
        assert!(!format!("{result:?}").contains(PRIVATE));
        result
    }
}

#[test]
fn blank_reuses_only_the_focused_normal_session_even_without_tab_read_permission() {
    let mut fixture = Fixture::new(json!([source(), destination()]));
    fixture
        .profiles
        .as_array_mut()
        .unwrap()
        .push(json!({"browser_instance_id":"other","session_id":"idle"}));
    let (receipt, label) = fixture.run_mode(Mode::Blank, |_, _| Ok(())).unwrap();
    assert_eq!(
        receipt,
        json!({"status":"completed","disposition":"created"})
    );
    assert!(label.contains("空白页"));
    let methods = fixture
        .calls
        .iter()
        .map(|call| call["method"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        methods,
        [
            "windows.getAll",
            "windows.getAll",
            "windows.get",
            "tabs.create"
        ]
    );
    assert_eq!(fixture.writes().len(), 1);
}

#[test]
fn blank_rejects_unusable_or_changed_windows_before_dispatch() {
    for windows in [
        json!([]),
        json!([{"id":3,"type":"normal","incognito":true,"focused":true}]),
        json!([source(),{"id":8,"type":"normal","incognito":false,"focused":true}]),
        json!([{"id":4,"type":"popup","incognito":false,"focused":true}]),
    ] {
        let mut f = Fixture::new(windows);
        let error = f.run_mode(Mode::Blank, |_, _| Ok(())).unwrap_err();
        assert_eq!(error.effect_state.as_deref(), Some("not_started"));
        assert!(f.writes().is_empty());
    }
    for (key, value) in [
        ("id", json!(0)),
        ("focused", json!(false)),
        ("state", json!("minimized")),
        ("incognito", json!(true)),
    ] {
        let mut f = Fixture::new(json!([source()]));
        let error = f
            .run_mode(Mode::Blank, |name, r| {
                if name == "windows.get" {
                    r["value"][key] = value.clone();
                }
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error.code, "target_changed");
        assert!(f.writes().is_empty());
    }
}

#[test]
fn blank_does_not_retry_or_report_success_for_ambiguous_creation() {
    for (key, value) in [
        ("windowId", json!(2)),
        ("id", json!(-1)),
        ("active", json!(false)),
        ("incognito", json!(true)),
        ("url", json!(URL)),
        ("pendingUrl", json!(URL)),
        ("missing", Value::Null),
        ("timeout", Value::Null),
    ] {
        let mut f = Fixture::new(json!([source()]));
        let error = f
            .run_mode(Mode::Blank, |name, reply| {
                if name == "tabs.create" {
                    match key {
                        "timeout" => return Err(ActionError::new("timeout", URL)),
                        "missing" => *reply = json!({"has_value":false}),
                        _ => reply["value"][key] = value.clone(),
                    }
                }
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error.effect_state.as_deref(), Some("unknown"));
        assert_eq!(f.writes().len(), 1);
    }
}

#[test]
fn blank_reserves_the_worker_until_the_creation_reply() {
    let mut reserved = Reservations::default();
    reserved.reserve(1, &BrowserCommand::OpenBlank).unwrap();
    for command in [
        BrowserCommand::OpenBlank,
        BrowserCommand::OpenIncognito,
        BrowserCommand::NextTab,
    ] {
        assert!(reserved.reserve(2, &command).is_err());
    }
    reserved.release(1);
    reserved.reserve(2, &BrowserCommand::NewWindow).unwrap();
    assert!(reserved.reserve(3, &BrowserCommand::OpenBlank).is_err());
}

#[test]
fn creates_once_on_the_focused_session_with_no_unrelated_tab_queries() {
    let mut f = Fixture::new(json!([source()]));
    f.profiles
        .as_array_mut()
        .unwrap()
        .push(json!({"browser_instance_id":"other","session_id":"idle"}));
    for requested in [None, Some("work")] {
        f.calls.clear();
        let (status, _) = f.run(requested, |_, _| Ok(())).unwrap();
        assert_eq!(
            status,
            json!({"status":"completed","disposition":"created"})
        );
        assert_eq!(
            f.calls
                .iter()
                .filter(|p| p["method"] == "windows.getAll")
                .count(),
            if requested.is_none() { 2 } else { 1 }
        );
        assert_eq!(
            f.calls
                .iter()
                .filter(|p| p["method"] == "tabs.query")
                .count(),
            2
        );
        let writes = f.writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0]["method"], "windows.create");
        assert_eq!(
            writes[0]["args"],
            json!([{"url":URL,"incognito":true,"focused":true,"type":"normal"}])
        );
    }
}

#[test]
fn reuses_a_normal_private_window_with_the_confirmed_pending_url_then_focuses_once() {
    let mut f = Fixture::new(
        json!([source(),{"id":9,"type":"popup","incognito":true,"focused":false},
        {"id":8,"type":"normal","state":"minimized","incognito":true,"focused":false},destination()]),
    );
    let (status, _) = f
        .run(None, |method, reply| {
            if method == "tabs.query" {
                reply["value"][0]["pendingUrl"] = json!(format!("{URL}2"));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(status["disposition"], "reused");
    let writes = f.writes();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0]["method"], "tabs.create");
    assert_eq!(
        writes[0]["args"],
        json!([{"url":format!("{URL}2"),"windowId":2,"active":true}])
    );
    assert_eq!(writes[1]["method"], "windows.update");
    assert_eq!(writes[1]["args"], json!([2,{"focused":true}]));
}

#[test]
fn does_not_query_private_tabs_or_guess_missing_or_ambiguous_identities() {
    let mut current = source();
    current["incognito"] = true.into();
    let mut f = Fixture::new(json!([current]));
    assert_eq!(
        f.run(None, |_, _| Ok(())).unwrap().0["disposition"],
        "already_incognito"
    );
    assert_eq!(f.calls.len(), 1);
    for windows in [
        json!([]),
        json!([destination()]),
        json!([source(), source()]),
        json!([source(),{"id":99,"type":"normal","focused":true,"incognito":false}]),
    ] {
        let mut f = Fixture::new(windows);
        assert!(f.run(None, |_, _| Ok(())).is_err());
        assert!(f.writes().is_empty());
    }
    for profiles in [
        json!([]),
        json!([{"browser_instance_id":"work"}]),
        json!([{"browser_instance_id":"work","session_id":"binding"},{"browser_instance_id":"work","session_id":"new"}]),
    ] {
        let mut f = Fixture::new(json!([source()]));
        f.profiles = profiles;
        assert!(f.run(None, |_, _| Ok(())).is_err());
        assert!(f.writes().is_empty());
    }
    let mut f = Fixture::new(json!([source()]));
    assert!(f.run(Some("missing"), |_, _| Ok(())).is_err());
    assert!(f.calls.is_empty());
}

#[test]
fn never_creates_after_focus_tab_or_address_changes_or_an_unsafe_url() {
    for (step, pointer, different) in [
        (1, "/incognito", json!(false)),
        (2, "/focused", json!(false)),
        (2, "/id", json!(2)),
        (3, "/0/id", json!(5)),
        (3, "/0/active", json!(false)),
        (3, "/0/windowId", json!(2)),
        (3, "/0/incognito", json!(true)),
        (3, "/0/url", json!("https://example.test/changed")),
        (3, "/0/pendingUrl", json!("https://example.test/other")),
    ] {
        let mut f = Fixture::new(json!([source(), destination()]));
        let mut pos = 0;
        let error = f
            .run(None, |method, reply| {
                if method != "windows.getAll" {
                    if step == pos {
                        if pointer.ends_with("/pendingUrl") {
                            reply["value"][0]["pendingUrl"] = different.clone();
                        } else {
                            *reply["value"].pointer_mut(pointer).unwrap() = different.clone();
                        }
                    }
                    pos += 1;
                }
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error.effect_state.as_deref(), Some("not_started"));
        assert!(f.writes().is_empty());
    }
    for url in [
        "",
        "file:///private",
        "javascript:alert(1)",
        "https:///private",
        "chrome://settings/",
        "https://user:private@example.test/",
        r"https://example.test\@private",
        "https://example.test/ private",
    ] {
        let mut f = Fixture::new(json!([source()]));
        assert!(f
            .run(None, |method, reply| {
                if method == "tabs.query" {
                    reply["value"][0]["url"] = json!(url);
                }
                Ok(())
            })
            .is_err());
        assert!(f.writes().is_empty());
    }
}

#[test]
fn absent_receipts_are_unconfirmed_and_a_partial_result_is_never_replayed() {
    for reply in [
        json!({"has_value":true,"value":null}),
        json!({"has_value":false}),
    ] {
        let mut f = Fixture::new(json!([source()]));
        let (receipt, message) = f
            .run(None, |method, r| {
                if method == "windows.create" {
                    *r = reply.clone()
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(receipt["status"], "requested");
        assert!(message.contains("确认"));
        assert_eq!(f.writes().len(), 1);
    }
    for method in ["windows.create", "tabs.create", "windows.update"] {
        for disconnected in [false, true] {
            let mut f = Fixture::new(if method == "windows.create" {
                json!([source()])
            } else {
                json!([source(), destination()])
            });
            let error = f
                .run(None, |name, reply| {
                    if method == name {
                        if disconnected {
                            return Err(ActionError::new(PRIVATE, URL));
                        }
                        reply["value"]["incognito"] = json!(false);
                    }
                    Ok(())
                })
                .unwrap_err();
            let partial = method == "windows.update";
            assert_eq!(
                error.effect_state.as_deref(),
                Some(if partial { "partial" } else { "unknown" })
            );
            assert_eq!(f.writes().len(), if partial { 2 } else { 1 });
        }
    }
}

#[test]
fn first_connection_failure_does_not_expose_rpc_text_or_misreport_focus_loss() {
    for (input, expected) in [
        ("target_changed", "target_changed"),
        ("timeout", "timeout"),
        ("unexpected_message", "browser_unavailable"),
    ] {
        let failure = perform(Mode::Incognito(None), &mut |op, _| {
            assert_eq!(op, "browser.profiles");
            Err(ActionError::new(input, URL))
        })
        .unwrap_err();
        assert_eq!(failure.code, expected);
        assert_eq!(failure.effect_state.as_deref(), Some("not_started"));
        assert!(!failure.message.contains(PRIVATE));
    }
}

#[test]
fn schema_requires_the_original_window_and_blocks_concurrent_requests_across_entry_points() {
    let mut raw = json!({"command":{"operation":"open_incognito"},"profile":"work"});
    let action: BrowserAction = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(serde_json::to_value(&action).unwrap(), raw);
    action.validate().unwrap();
    assert!(action.command.needs_target());
    raw["command"]["url"] = json!(URL);
    assert!(serde_json::from_value::<BrowserAction>(raw).is_err());
    let executor = BrowserExecutor::new(Default::default());
    assert!(executor.submit(9, action).is_err());
    assert!(!executor.is_running(9));
    let mut reserved = Reservations::default();
    let command = BrowserCommand::OpenIncognito;
    reserved.reserve(2, &BrowserCommand::NewWindow).unwrap();
    assert!(reserved.reserve(3, &command).is_err());
    reserved.release(2);
    reserved.reserve(1, &command).unwrap();
    assert!(reserved.reserve(2, &BrowserCommand::NextTab).is_err());
    assert!(reserved.reserve(3, &command).is_err());
    reserved.release(1);
    reserved.reserve(3, &command).unwrap();
}
