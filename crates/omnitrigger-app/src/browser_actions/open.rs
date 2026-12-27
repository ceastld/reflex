//! 在原 Chrome 窗口新建空白页，或用无痕窗口打开当前网页。创建请求只发送一次。
use super::{Fault, ScriptTarget};
use crate::script_browser::page::{foreground, identity, web_address, PageClient, Window};
use omnitrigger_actions::ActionError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[cfg(all(test, windows))]
mod bridge_tests;
#[cfg(test)]
mod tests;

type Receipt = (Value, &'static str);
type Rpc<'a> = dyn FnMut(&str, Value) -> Result<Value, ActionError> + 'a;

#[derive(Clone, Copy)]
pub(super) enum Mode<'a> {
    Blank,
    Incognito(Option<&'a str>),
}

fn changed() -> Fault {
    Fault::before(
        "target_changed",
        "无法确认原 Chrome 窗口或标签页，请保持网页在前台。",
    )
}

fn before_creation(error: ActionError) -> Fault {
    match error.code.as_str() {
        "target_changed" => changed(),
        "timeout" => Fault::before("timeout", "浏览器响应超时，未发送打开请求。"),
        _ => unavailable(),
    }
}

fn unavailable() -> Fault {
    Fault::before(
        "browser_unavailable",
        "请检查 Chrome 扩展与浏览器连接器的连接状态。",
    )
}

fn unknown() -> Fault {
    Fault {
        code: "open_unconfirmed".into(),
        message: "浏览器未确认打开结果，请先在 Chrome 中检查。".into(),
        effect_state: Some("unknown".into()),
    }
}

pub(super) fn execute(
    config: &Path,
    mode: Mode<'_>,
    target: &ScriptTarget,
    stopping: &AtomicBool,
) -> Result<Receipt, Fault> {
    if matches!(mode, Mode::Blank) {
        // 入队时已检查进程与窗口角色。这里只需验证原窗口身份和焦点，标题变化不影响新建。
        let ready = || !stopping.load(Ordering::Acquire) && target.ensure_foreground().is_ok();
        if !ready() {
            return Err(changed());
        }
        return open_with(config, mode, ready);
    }
    let original = foreground(target.info().ok()).ok_or_else(changed)?;
    open_with(config, mode, || {
        !stopping.load(Ordering::Acquire)
            && foreground(target.info().ok()).as_ref() == Some(&original)
    })
}

fn open_with(config: &Path, mode: Mode<'_>, ready: impl Fn() -> bool) -> Result<Receipt, Fault> {
    let client = PageClient::new(config, Instant::now() + Duration::from_secs(10));
    // 避免在动作排队、连接器握手或打开标签页期间切换窗口后继续操作。
    perform(mode, &mut |method, params| {
        client.call(method, params, &ready)
    })
}

struct Source {
    options: Value,
    window: Window,
    destination: Option<i32>,
}

fn call(rpc: &mut Rpc<'_>, options: &Value, method: &str, args: Value) -> Result<Value, Fault> {
    let write = matches!(method, "windows.create" | "tabs.create" | "windows.update");
    let params = json!({"method":method,"args":args,"options":options});
    let mut reply = rpc("browser.call", params).map_err(|e| {
        // 错误原文、代码及响应可能包含地址、标题等私有数据。
        if write && e.effect_state.as_deref() != Some("not_started") {
            unknown()
        } else {
            before_creation(e)
        }
    })?;
    match reply["has_value"].as_bool() {
        Some(true) if reply.get("value").is_some() => Ok(reply["value"].take()),
        Some(false) if method == "windows.create" => Ok(Value::Null),
        _ if write => Err(unknown()),
        _ => Err(unavailable()),
    }
}

fn select(requested: Option<&str>, rpc: &mut Rpc<'_>) -> Result<Source, Fault> {
    let profiles = rpc("browser.profiles", json!({})).map_err(before_creation)?;
    let mut ids = HashSet::new();
    let mut selected = None;
    for profile in profiles.as_array().ok_or_else(unavailable)? {
        let id = identity(profile, "browser_instance_id").ok_or_else(unavailable)?;
        if requested.is_some_and(|expected| expected != id) {
            continue;
        }
        if !ids.insert(id) {
            return Err(Fault::before(
                "ambiguous_profile",
                "浏览器配置身份重复，已取消。",
            ));
        }
        let session = identity(profile, "session_id").ok_or_else(unavailable)?;
        let options = json!({"profile":id,"expectedSessionId":session});
        // 同一浏览器配置内找目标。禁止 populate，避免读取无关标签页。
        let list = call(
            rpc,
            &options,
            "windows.getAll",
            json!([{"windowTypes":["normal"]}]),
        )?;
        let windows: Vec<Window> = serde_json::from_value(list).map_err(|_| changed())?;
        let mut window_ids = HashSet::new();
        if windows.iter().any(|w| w.id < 0 || !window_ids.insert(w.id)) {
            return Err(changed());
        }
        let destination = windows
            .iter()
            .filter(|w| w.kind == "normal" && w.incognito)
            .min_by_key(|w| w.state.as_deref() == Some("minimized"))
            .map(|w| w.id);
        for window in windows
            .into_iter()
            .filter(|w| w.kind == "normal" && w.focused)
        {
            if window.state.as_deref() == Some("minimized") {
                return Err(changed());
            }
            if selected.is_some() {
                return Err(Fault::before(
                    "ambiguous_window",
                    "有多个前台窗口，无法唯一确定目标 Chrome 窗口。",
                ));
            }
            selected = Some(Source {
                options: options.clone(),
                window,
                destination,
            });
        }
    }
    if ids.is_empty() {
        return Err(Fault::before(
            "profile_unavailable",
            "所需的 Chrome 配置尚未连接。",
        ));
    }
    selected.ok_or_else(changed)
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Tab {
    id: i32,
    window_id: i32,
    active: bool,
    incognito: bool,
    url: Option<String>,
    pending_url: Option<String>,
}

impl Source {
    fn query(&self, rpc: &mut Rpc<'_>) -> Result<Tab, Fault> {
        let tabs = call(
            rpc,
            &self.options,
            "tabs.query",
            json!([{"windowId":self.window.id,"active":true}]),
        )?;
        let [tab]: [Tab; 1] = serde_json::from_value(tabs).map_err(|_| changed())?;
        if tab.id < 0 || tab.window_id != self.window.id || !tab.active || tab.incognito {
            return Err(changed());
        }
        Ok(tab)
    }

    fn check_window(&self, id: i32, rpc: &mut Rpc<'_>) -> Result<(), Fault> {
        let reply = call(rpc, &self.options, "windows.get", json!([id]))?;
        let current: Window = serde_json::from_value(reply).map_err(|_| changed())?;
        let valid = if id == self.window.id {
            current.usable()
        } else {
            current.incognito && current.kind == "normal" && !current.focused
        };
        if current.id != id || !valid {
            return Err(changed());
        }
        Ok(())
    }
}

fn perform(mode: Mode<'_>, rpc: &mut Rpc<'_>) -> Result<Receipt, Fault> {
    match mode {
        Mode::Blank => open_blank(select(None, rpc)?, rpc),
        Mode::Incognito(requested) => open_incognito(select(requested, rpc)?, rpc),
    }
}

fn open_blank(source: Source, rpc: &mut Rpc<'_>) -> Result<Receipt, Fault> {
    const URL: &str = "about:blank";
    if !source.window.usable() {
        return Err(Fault::before(
            "ordinary_window_required",
            "请在 Chrome 普通窗口中打开空白页。",
        ));
    }
    // 只复核窗口，不查询原标签页。即使当前是浏览器起始页，也可以新开空白页。
    let id = source.window.id;
    source.check_window(id, rpc)?;
    let reply = call(
        rpc,
        &source.options,
        "tabs.create",
        json!([{"windowId":id,"url":URL,"active":true}]),
    )?;
    let opened: Tab = serde_json::from_value(reply).map_err(|_| unknown())?;
    // 扩展可能省略网址。若确实返回了地址，必须与请求一致。
    if opened.id < 0
        || opened.window_id != id
        || opened.incognito
        || !opened.active
        || [opened.url, opened.pending_url]
            .iter()
            .flatten()
            .any(|url| !url.is_empty() && url != URL)
    {
        return Err(unknown());
    }
    Ok((
        json!({"status":"completed","disposition":"created"}),
        "已在原 Chrome 窗口新建空白页。",
    ))
}

fn open_incognito(source: Source, rpc: &mut Rpc<'_>) -> Result<Receipt, Fault> {
    if source.window.incognito {
        return Ok((
            json!({"status":"completed","disposition":"already_incognito"}),
            "当前已是无痕窗口，没有重复打开。",
        ));
    }
    let tab = source.query(rpc)?;
    let url = tab
        .pending_url
        .as_deref()
        .filter(|url| !url.is_empty())
        .or(tab.url.as_deref())
        .filter(|url| !url.is_empty())
        .ok_or_else(|| {
            Fault::before(
                "permission_required",
                "请启用读取标签页的权限并更新 Chrome 扩展。",
            )
        })?;
    if url.len() > 64 * 1024 || !web_address(url) {
        return Err(Fault::before(
            "unsupported_url",
            "只支持不含用户名和密码的 HTTP 或 HTTPS 网页。",
        ));
    }
    if let Some(id) = source.destination {
        source.check_window(id, rpc)?;
    }
    source.check_window(source.window.id, rpc)?;
    if source.query(rpc)? != tab {
        return Err(changed());
    }

    let Some(id) = source.destination else {
        let result = call(
            rpc,
            &source.options,
            "windows.create",
            json!([{
                "url":url,"incognito":true,"focused":true,"type":"normal"
            }]),
        )?;
        // 未获无痕访问权限时可能打开成功但收不到窗口对象。
        if result.is_null() {
            return Ok((
                json!({"status":"requested","disposition":"unconfirmed"}),
                "已请求打开无痕窗口，请在 Chrome 中确认。",
            ));
        }
        let created: Window = serde_json::from_value(result).map_err(|_| unknown())?;
        if created.id < 0
            || created.id == source.window.id
            || !created.incognito
            || created.kind != "normal"
            || !created.focused
        {
            return Err(unknown());
        }
        return Ok((
            json!({"status":"completed","disposition":"created"}),
            "已在新无痕窗口打开当前网址。",
        ));
    };

    let reply = call(
        rpc,
        &source.options,
        "tabs.create",
        json!([{"windowId":id,"url":url,"active":true}]),
    )?;
    let opened: Tab = serde_json::from_value(reply).map_err(|_| unknown())?;
    if opened.id < 0
        || opened.id == tab.id
        || opened.window_id != id
        || !opened.incognito
        || !opened.active
    {
        return Err(unknown());
    }
    // 创建已确认。后续聚焦被拒绝或断连都不能再创建第二个标签。
    let focused = call(
        rpc,
        &source.options,
        "windows.update",
        json!([id,{"focused":true}]),
    )
    .ok()
    .and_then(|v| serde_json::from_value::<Window>(v).ok());
    if !focused.is_some_and(|w| w.id == id && w.kind == "normal" && w.focused && w.incognito) {
        return Err(Fault {
            code: "focus_unconfirmed".into(),
            message: "已在无痕窗口打开标签页，未确认窗口聚焦，请切换到该窗口查看。".into(),
            effect_state: Some("partial".into()),
        });
    }
    Ok((
        json!({"status":"completed","disposition":"reused"}),
        "已在现有无痕窗口打开当前网址。",
    ))
}
