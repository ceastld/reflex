//! 只取得原资源管理器或桌面的选区。收藏的是路径，不打开文件，也不经过系统剪贴板。
use super::{connect, root, Host};
use crate::selection_actions::{
    file_menu_selection, MenuSelection, MENU_TARGET_CHANGED, SELECTION_CHANGED,
};
use omnitrigger_actions::CancellationToken;
use omnitrigger_windows::{
    stat_local_path, validate_explorer_context, validate_local_path, ExplorerContextSnapshot,
    LocalPathKind, ScriptTarget,
};
use regex::Regex;
use std::sync::LazyLock;

#[cfg(test)]
mod tests;

pub(super) const SAVED: &str = "所选路径已保存到 EaClip 收藏。";
const SELECT: &str = "请先在资源管理器或 Windows 原生桌面选中文件或文件夹。";
const INVALID: &str = "需要完整、互不重复的本机普通路径。请检查选区或减少数量。";
const UNAVAILABLE: &str = "部分路径不可用。只支持本机固定盘上的普通文件和文件夹，未保存。";

pub(super) fn validate_paths(paths: &[String]) -> Result<(), String> {
    // Explorer 和桌面共用上限。整批拒绝，不能让宿主静默裁掉、合并或改写其中一项。
    static INVISIBLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").unwrap());
    if paths.is_empty() {
        return Err(SELECT.into());
    }
    validate_explorer_context(&ExplorerContextSnapshot {
        current_directory: None,
        selected_paths: paths.to_vec(),
    })
    .map_err(|_| INVALID)?;
    if paths.iter().any(|p| {
        p.trim() != p
            || p.ends_with('\\')
            || p.contains('/')
            || INVISIBLE.is_match(p)
            || validate_local_path(p).is_err()
    }) {
        return Err(INVALID.into());
    }
    Ok(())
}

/// 对每个原路径核对实际卷和祖先属性。只看元数据，不解析快捷方式，也不枚举目录。
pub(super) fn inspect(paths: &[String]) -> Result<Vec<bool>, String> {
    validate_paths(paths)?;
    paths
        .iter()
        .map(|path| match stat_local_path(path, || Ok(())) {
            Ok(LocalPathKind::File) => Ok(false),
            Ok(LocalPathKind::Directory) => Ok(true),
            _ => Err(UNAVAILABLE.into()),
        })
        .collect()
}

fn capture_with<T>(
    mut read: impl FnMut() -> Result<Option<MenuSelection>, String>,
    prepare: impl FnOnce() -> Result<T, String>,
) -> Result<(T, Vec<String>), String> {
    let selection = read()?.ok_or(SELECT)?;
    validate_paths(&selection.paths)?;
    let host = prepare()?;
    if read()?.as_ref() != Some(&selection) {
        return Err(SELECTION_CHANGED.into());
    }
    Ok((host, selection.paths))
}

pub(super) fn capture(
    target: &ScriptTarget,
    token: &CancellationToken,
) -> Result<(Host, Vec<String>), String> {
    let result = capture_with(
        || {
            target
                .ensure_foreground()
                .map_err(|_| MENU_TARGET_CHANGED)?;
            file_menu_selection(target, token)
        },
        || {
            let host = connect(&root()?).map_err(|_| "未能连接 EaClip，请检查扩展状态。")?;
            if host.peer.registration.is_some() && host.ready() != Ok(true) {
                return Err("EaClip 实例已变化或暂不可用，未保存。".into());
            }
            Ok(host)
        },
    )?;
    target
        .ensure_foreground()
        .map_err(|_| MENU_TARGET_CHANGED)?;
    Ok(result)
}
