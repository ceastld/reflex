//! 仅在用户选择“复制选区收藏”时请求 EaClip 执行一次 Ctrl+C。
//! 不给只读“选中收藏”加入复制回退，不传入或重读旧剪贴板。
use super::{connect_checked, root, Host, Verb};
use crate::selected_text_helper;
use crate::selection_actions::{read_files, FileUse};
use omnitrigger_actions::CancellationToken;
use omnitrigger_core::WindowRole;
use omnitrigger_windows::{CopyFocus, CopyFocusError, ScriptTarget};
use serde_json::Value;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

pub(crate) const UNSAFE: &str = "当前窗口不适合发送 Ctrl+C，已取消。";
pub(crate) const FOCUS: &str = "无法核对原焦点，未请求复制。";
pub(crate) const BUSY: &str = "请松开修饰键、C 键和鼠标按键后重试。";
pub(crate) const HOST_VERSION: &str = "复制选区收藏需要 EaClip 0.34.9 或更新的独立桌面版，已取消。";
pub(crate) const EMPTY: &str = "请在原窗口选中文件或一段文字，未请求复制。";
const COPY_WINDOW: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Shell,
    Editor,
    Application,
}

fn source(process: &str, role: WindowRole) -> Result<Source, &'static str> {
    let process = process.to_ascii_lowercase();
    let name = process.strip_suffix(".exe").unwrap_or(&process);
    if name == "explorer" && matches!(role, WindowRole::Desktop | WindowRole::Application) {
        return Ok(Source::Shell);
    }
    if role != WindowRole::Application || name.is_empty() {
        return Err(UNSAFE);
    }
    // 通用窗口角色还包括终端和远程桌面，Ctrl+C 在这些程序里可能会中止任务。
    match name {
        "cmd"
        | "powershell"
        | "powershell_ise"
        | "pwsh"
        | "conhost"
        | "openconsole"
        | "windowsterminal"
        | "windowsterminalpreview"
        | "wt"
        | "wsl"
        | "wslhost"
        | "ssh"
        | "bash"
        | "mintty"
        | "putty"
        | "kitty"
        | "wezterm-gui"
        | "alacritty"
        | "conemu"
        | "conemu64"
        | "cmder"
        | "xshell"
        | "mobaxterm"
        | "tabby"
        | "securecrt"
        | "mstsc"
        | "msrdc"
        | "credentialuibroker"
        | "logonui"
        | "lockapp"
        | "consent"
        | "omnitrigger"
        | "cliphost-gpui"
        | "cliphost-app" => Err(UNSAFE),
        // 编辑器可能在没有选择时复制整行，或将组合传给嵌入的终端。
        "code" | "code - insiders" | "devenv" | "cursor" | "windsurf" | "idea64" | "pycharm64"
        | "rider64" | "webstorm64" | "sublime_text" => Ok(Source::Editor),
        _ => Ok(Source::Application),
    }
}

/// 只排除在已知应用内一定不能复制的入口。实际调用仍检查原窗口、焦点与选区。
pub(crate) fn supports_application(process: &str) -> bool {
    source(process, WindowRole::Application).is_ok()
}

fn focus_error(err: CopyFocusError) -> &'static str {
    match err {
        CopyFocusError::Changed => FOCUS,
        CopyFocusError::Protected => UNSAFE,
        CopyFocusError::Busy => BUSY,
    }
}

// 只在提交前给触发组合的释放留出短窗口。焦点变化立刻停止，不猜测新目标。
fn wait_release(
    mut inspect: impl FnMut() -> Result<(), CopyFocusError>,
    mut wait: impl FnMut(),
) -> Result<(), &'static str> {
    for _ in 0..20 {
        match inspect() {
            Err(CopyFocusError::Busy) => wait(),
            result => return result.map_err(focus_error),
        }
    }
    inspect().map_err(focus_error)
}

// 核对实际运行版本，安装清单不一定与已登记的开发宿主相同。
// 只把宿主自报的连接字段作为兼容性约束，不据此推断其他动作的执行来源。
fn check_host(data: &Value, debug: bool) -> Result<(), &'static str> {
    let host = &data["clipHost"];
    let version = host["fileVersion"]
        .as_str()
        .and_then(|v| semver::Version::parse(v).ok())
        .ok_or(HOST_VERSION)?;
    if version < semver::Version::new(0, 34, 9)
        || host["assemblyVersion"] != host["fileVersion"]
        || host["isDebugConfiguration"] != debug
        || data["quicker"]["connected"] != false
    {
        return Err(HOST_VERSION);
    }
    Ok(())
}

fn check_running_host(host: &Host) -> Result<(), String> {
    let info = host.get("health/app-info")?;
    check_host(&info, host.peer.registration.is_some())?;
    host.check_owner()
}

fn verify_selection(
    target: &ScriptTarget,
    token: &CancellationToken,
    origin: Source,
) -> Result<(), String> {
    if origin == Source::Shell {
        let paths = read_files(target, token, FileUse::CopyDraft)?;
        if paths.is_none_or(|p| p.is_empty()) {
            return Err(EMPTY.into());
        }
    }
    // 编辑器需要确认有非空选区，只比较范围端点，不读取选中的正文。
    selected_text_helper::verify_copy_focus(target, token, origin == Source::Editor).map_err(|e| {
        match e.code.as_str() {
            "selection_protected" => UNSAFE,
            "selection_empty" | "selection_multiple" => EMPTY,
            _ => FOCUS,
        }
        .into()
    })
}

fn waiting_focus(elapsed: Duration, state: Result<(), CopyFocusError>) -> Result<(), String> {
    if elapsed >= COPY_WINDOW {
        return Err(FOCUS.into());
    }
    match state {
        // 触发组合可能还未松开。提交前仍须通过 wait_release 和最后一次焦点核对。
        Ok(()) | Err(CopyFocusError::Busy) => Ok(()),
        Err(e) => Err(focus_error(e).into()),
    }
}

pub(super) fn run(target: ScriptTarget) -> Result<(), String> {
    let started = Instant::now();
    let info = target.info().map_err(|_| FOCUS)?;
    if !info.is_foreground || info.process_id == std::process::id() {
        return Err(UNSAFE.into());
    }
    let origin = source(&info.process_name, info.window_role)?;
    let focus = CopyFocus::capture(&target).map_err(focus_error)?;
    let host = connect_checked(&root()?, &|| {
        waiting_focus(started.elapsed(), focus.check(&target))
    })?;
    if info.process_id == host.peer.pid {
        return Err(UNSAFE.into());
    }
    check_running_host(&host)?;
    wait_release(
        || focus.check(&target),
        || std::thread::sleep(Duration::from_millis(20)),
    )?;
    verify_selection(&target, &CancellationToken::new(), origin)?;
    let hwnd = target.snapshot().map_err(|_| FOCUS)?.window_handle;
    let body = Verb::CollectCopy.request(hwnd, None)?;
    // EaClip 自行获取前台并执行复制。只在最后一次本机核对通过后提交一次。
    host.send_checked("host/verb", body, || {
        if started.elapsed() >= COPY_WINDOW {
            return Err(FOCUS.into());
        }
        focus.check(&target).map_err(|e| focus_error(e).into())
    })
}
