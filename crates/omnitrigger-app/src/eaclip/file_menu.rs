//! 在工作线程分别核对连接前后的选区。不得把启动期间的新选择交给旧请求。
use super::{connect_checked, file_menu_request, root, Host, InvocationSource, MENU_WRONG_WINDOW};
use crate::selection_actions::{
    file_menu_selection, MenuSelection, MENU_TARGET_CHANGED, SELECTION_CHANGED,
};
use omnitrigger_actions::CancellationToken;
use omnitrigger_windows::ScriptTarget;
use serde_json::Value;

#[cfg(test)]
mod tests;

fn with_selection<T>(
    hwnd: usize,
    mut read: impl FnMut() -> Result<Option<MenuSelection>, String>,
    prepare: impl FnOnce() -> Result<T, String>,
    submit: impl FnOnce(T, Value) -> Result<(), String>,
) -> Result<(), String> {
    let original = read()?;
    let request = file_menu_request(
        hwnd,
        original
            .as_ref()
            .map(|s| s.paths.clone())
            .unwrap_or_default(),
    )?;
    // 可能需要校验安装、启动宿主或等待现有实例就绪，不能只检查顶层 HWND。
    let host = prepare()?;
    if original != read()? {
        return Err(SELECTION_CHANGED.into());
    }
    submit(host, request)
}

fn read_selection(
    own: bool,
    source: InvocationSource,
    read: impl FnOnce() -> Result<Option<MenuSelection>, String>,
) -> Result<Option<MenuSelection>, String> {
    match (own, source) {
        // 点击工作区按钮后即使已切到资源管理器，也不能读取那里的选区。
        (false, InvocationSource::WorkspaceButton) => Err(MENU_TARGET_CHANGED.into()),
        (false, _) => read(),
        (true, InvocationSource::Action) => Err(MENU_WRONG_WINDOW.into()),
        (
            true,
            InvocationSource::QuickSearch
            | InvocationSource::PanelButton
            | InvocationSource::WorkspaceButton,
        ) => Ok(None),
    }
}

pub(super) fn run(target: ScriptTarget, source: InvocationSource) -> Result<(), String> {
    let check = || {
        target
            .ensure_foreground()
            .map_err(|_| MENU_TARGET_CHANGED.to_owned())
    };
    check()?;
    let snapshot = target.snapshot().map_err(|_| MENU_TARGET_CHANGED)?;
    let own = snapshot.process_id == std::process::id();
    let token = CancellationToken::new();
    with_selection(
        snapshot.window_handle,
        || {
            check()?;
            read_selection(own, source, || file_menu_selection(&target, &token))
        },
        || {
            let host = connect_checked(&root()?, &check)?;
            if snapshot.process_id == host.peer.pid {
                return Err(MENU_WRONG_WINDOW.into());
            }
            // 先完成可能需要等待的开发实例登记和数据目录复核，再取第二份选区。
            if host.peer.registration.is_some() {
                host.check_owner()?;
                if !host.ready_checked(&check)? {
                    return Err("EaClip 窗口尚未就绪，未发送命令。".into());
                }
            }
            Ok(host)
        },
        |host: Host, body| host.send_checked("host/verb", body, check),
    )
}
