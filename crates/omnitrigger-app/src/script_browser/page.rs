//! 原前台网页的会话客户端与只读查询。错误不转发网页数据或连接器原文。
use super::{BrowserHost, CancellationToken};
use omnitrigger_core::WindowRole;
use omnitrigger_windows::{ScriptTarget, ScriptTargetInfo};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

const CONNECT: &str = "请检查浏览器连接器和 Chrome 扩展的标签页权限。";
const PROFILE: &str = "请只连接一个 Chrome 配置后再收藏网页。";
const WINDOW: &str = "请保持原 Chrome 普通窗口在前台，暂不支持无痕窗口。";
const TAB: &str = "无法确认当前标签页，请等待网页加载完成并保持原标签页。";
const PAGE: &str = "请选择有标题、不含登录凭据的 HTTP 或 HTTPS 网页。";

#[derive(Clone, Copy)]
pub(crate) enum PageUse {
    Collection,
    CopyUrl,
    CopyWithTitle,
}

pub(crate) fn foreground_page(
    target: &ScriptTarget,
    purpose: PageUse,
) -> Result<(String, String), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let client = PageClient::new(&crate::settings::path(), deadline);
    let result = read_page(
        purpose,
        || target.info().ok(),
        |operation, params| client.call(operation, params, || true).ok(),
    );
    if Instant::now() >= deadline {
        return Err("读取当前网页超时，请重新触发。".into());
    }
    result.map_err(str::to_owned)
}

/// 每次动作独立持有连接、时限和取消状态，不启动脚本宿主。
pub(crate) struct PageClient {
    host: BrowserHost,
    token: CancellationToken,
    deadline: Instant,
}

impl PageClient {
    pub(crate) fn new(config: &Path, deadline: Instant) -> Self {
        Self {
            host: BrowserHost {
                config: config.to_owned(),
                state: Mutex::new(None),
            },
            token: CancellationToken::new(),
            deadline,
        }
    }

    pub(crate) fn call(
        &self,
        operation: &str,
        params: Value,
        ready: impl Fn() -> bool,
    ) -> Result<Value, omnitrigger_actions::ActionError> {
        self.host
            .call_checked(operation, params, &self.token, self.deadline, Some(&ready))
    }
}

#[derive(Deserialize)]
pub(crate) struct Window {
    pub(crate) id: i32,
    pub(crate) focused: bool,
    pub(crate) incognito: bool,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) state: Option<String>,
}

impl Window {
    pub(crate) fn usable(&self) -> bool {
        self.id >= 0
            && self.focused
            && !self.incognito
            && self.kind == "normal"
            && self.state.as_deref() != Some("minimized")
    }
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Tab {
    id: i32,
    window_id: i32,
    active: bool,
    incognito: bool,
    status: String,
    pending_url: Option<String>,
    #[serde(default)]
    title: String,
    url: String,
}

fn valid_page(purpose: PageUse, title: &str, url: &str) -> bool {
    match purpose {
        PageUse::Collection if title.trim().is_empty() || title.chars().any(char::is_control) => {
            return false
        }
        PageUse::CopyWithTitle
            if title.trim().is_empty()
                || title
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')) =>
        {
            return false
        }
        _ => {}
    }
    web_address(url)
}

pub(crate) fn web_address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !authority.is_empty()
        && !authority.contains('@')
        && !url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        && url::Url::parse(url).is_ok_and(|parsed| parsed.has_host())
}

pub(crate) fn identity<'a>(profile: &'a Value, key: &str) -> Option<&'a str> {
    profile[key].as_str().filter(|id| {
        !id.is_empty()
            && id.trim() == *id
            && id.encode_utf16().count() <= 128
            && !id.chars().any(char::is_control)
    })
}

pub(crate) fn foreground(info: Option<ScriptTargetInfo>) -> Option<(u32, String)> {
    info.filter(|info| {
        info.is_foreground
            && info.window_role == WindowRole::Application
            && info.process_name.eq_ignore_ascii_case("chrome.exe")
    })
    .map(|info| (info.process_id, info.title))
}

fn read_page(
    purpose: PageUse,
    mut target: impl FnMut() -> Option<ScriptTargetInfo>,
    mut rpc: impl FnMut(&str, Value) -> Option<Value>,
) -> Result<(String, String), &'static str> {
    let original = foreground(target()).ok_or(WINDOW)?;
    let profiles = rpc("browser.profiles", json!({})).ok_or(CONNECT)?;
    let [profile] = profiles.as_array().ok_or(PROFILE)?.as_slice() else {
        return Err(PROFILE);
    };
    let options = json!({
        "profile": identity(profile,"browser_instance_id").ok_or(PROFILE)?,
        "expectedSessionId": identity(profile,"session_id").ok_or(PROFILE)?,
    });
    let mut call = |method: &str, arg: Value| {
        let params = json!({"method":method, "args":[arg], "options":options});
        let mut reply = rpc("browser.call", params).ok_or(CONNECT)?;
        if reply["has_value"] != true {
            return Err(CONNECT);
        }
        Ok(reply["value"].take())
    };

    // 不用 populate 枚举其他标签。只复查已选中的会话、窗口和标签，不改选最近窗口。
    let windows: Vec<Window> =
        serde_json::from_value(call("windows.getAll", json!({"windowTypes":["normal"]}))?)
            .map_err(|_| WINDOW)?;
    let mut focused = windows.iter().filter(|w| w.focused);
    let window = focused.next().filter(|w| w.usable()).ok_or(WINDOW)?;
    if focused.next().is_some() {
        return Err(WINDOW);
    }
    let tabs = call("tabs.query", json!({"windowId":window.id,"active":true}))?;
    let [tab]: [Tab; 1] = serde_json::from_value(tabs).map_err(|_| TAB)?;
    if tab.id < 0
        || tab.window_id != window.id
        || !tab.active
        || tab.incognito
        || tab.status != "complete"
        || tab.pending_url.is_some()
    {
        return Err(TAB);
    }
    if !valid_page(purpose, &tab.title, &tab.url) {
        return Err(PAGE);
    }
    let current: Tab = serde_json::from_value(call("tabs.get", json!(tab.id))?).map_err(|_| TAB)?;
    if current != tab {
        return Err(TAB);
    }
    let last: Window =
        serde_json::from_value(call("windows.get", json!(window.id))?).map_err(|_| WINDOW)?;
    if !last.usable() || last.id != window.id || foreground(target()).ok_or(WINDOW)? != original {
        return Err(WINDOW);
    }
    Ok((tab.title, tab.url))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.test/p?q=1#section";

    fn sample(
        foreground: bool,
        change: impl Fn(&str, &mut Value),
    ) -> Result<(String, String), &'static str> {
        let mut first = true;
        let window = json!({"id":3,"type":"normal","focused":true,"incognito":false});
        let tab = json!({"id":9,"windowId":3,"active":true,"incognito":false,
            "status":"complete","title":"测试标题","url":URL});
        read_page(
            PageUse::Collection,
            || {
                Some(ScriptTargetInfo {
                    process_name: "chrome.exe".into(),
                    process_id: 7,
                    window_role: WindowRole::Application,
                    is_foreground: std::mem::take(&mut first) || foreground,
                    title: "测试标题 - Google Chrome".into(),
                })
            },
            |operation, params| {
                if operation == "browser.profiles" {
                    let mut profiles = json!([{"browser_instance_id":"work","session_id":"one"}]);
                    change(operation, &mut profiles);
                    return Some(profiles);
                }
                assert_eq!(operation, "browser.call");
                assert_eq!(
                    params["options"],
                    json!({"profile":"work","expectedSessionId":"one"})
                );
                let method = params["method"].as_str().unwrap();
                let (args, mut value) = match method {
                    "windows.getAll" => (json!([{"windowTypes":["normal"]}]), json!([window])),
                    "tabs.query" => (json!([{"windowId":3,"active":true}]), json!([tab])),
                    "tabs.get" => (json!([9]), tab.clone()),
                    "windows.get" => (json!([3]), window.clone()),
                    _ => panic!("不应请求其他浏览器接口"),
                };
                assert_eq!(params["args"], args);
                change(method, &mut value);
                Some(json!({"has_value":true,"value":value}))
            },
        )
    }

    #[test]
    fn reads_only_the_original_page_on_one_session() {
        assert_eq!(sample(true, |_, _| {}), Ok(("测试标题".into(), URL.into())));
        assert_eq!(sample(false, |_, _| {}), Err(WINDOW));
        for (method, path, value, expected) in [
            ("browser.profiles", "/0/session_id", json!(""), PROFILE),
            ("browser.profiles", "", json!([{}, {}]), PROFILE),
            ("windows.getAll", "/0/incognito", json!(true), WINDOW),
            ("tabs.query", "/0/status", json!("loading"), TAB),
            ("tabs.get", "/id", json!(42), TAB),
            ("tabs.get", "/active", json!(false), TAB),
            ("tabs.get", "/title", json!("另一个标题"), TAB),
            (
                "tabs.get",
                "/url",
                json!("https://example.test/private"),
                TAB,
            ),
            ("windows.get", "/focused", json!(false), WINDOW),
        ] {
            let result = sample(true, |name, reply| {
                if name == method {
                    *reply.pointer_mut(path).unwrap() = value.clone();
                }
            });
            assert_eq!(result, Err(expected), "{method} {path}");
        }
    }

    #[test]
    fn rejects_non_web_addresses_credentials_and_missing_titles() {
        for address in [
            "chrome://settings",
            "file:///a",
            "https://a:b@example.test/",
            "https:///missing",
            "https://example.test/\r\n",
        ] {
            for purpose in [
                PageUse::Collection,
                PageUse::CopyUrl,
                PageUse::CopyWithTitle,
            ] {
                assert!(!valid_page(purpose, "标题", address));
            }
        }
        assert!(!valid_page(PageUse::Collection, "  ", URL));
        assert!(!valid_page(PageUse::Collection, "标题\n附加行", URL));
        assert!(valid_page(
            PageUse::Collection,
            "本地",
            "http://[::1]:8080/p@q"
        ));
        assert!(valid_page(PageUse::CopyUrl, "", URL));
        assert!(valid_page(PageUse::CopyWithTitle, "标题\r\n附加行", URL));
        assert!(!valid_page(PageUse::CopyWithTitle, " \t ", URL));
        assert!(!valid_page(PageUse::CopyWithTitle, "标题\0", URL));
    }
}
