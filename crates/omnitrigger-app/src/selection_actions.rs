//! 内置选区操作。只读触发时的原窗口，单次请求只保留一个选择窗口。
mod links;
mod picker;
mod search;
mod ui;
pub(crate) use ui::url_input;

use crate::{HitSource, Workspace};
use gpui::{App, Context, WindowHandle};
use links::Link;
use omnitrigger_actions::CancellationToken;
use omnitrigger_windows::{ScriptTarget, ShortcutTarget};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use search::Destination;
use serde::{Deserialize, Serialize};
use std::{
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::Duration,
};

pub(crate) const DEFAULT_SEARCH: &str = "https://www.google.com/search?q=%s";
const ORIGINAL: &str = "无法确认原窗口，请在选中文字的窗口中重新触发。";
pub(crate) const TOO_MANY_FILES: &str = "选择过多或路径过长，请减少选择后重试。";
pub(crate) const FILES_REQUIRED: &str = "请选择具有文件系统路径的文件或文件夹。";
pub(crate) const DESKTOP_UNCONFIRMED: &str = "无法确认桌面选区，请保持桌面在前台并重新选择。";
pub(crate) const FOLDER_UNCONFIRMED: &str = "无法确认资源管理器选区，请保持原标签页在前台后重试。";
pub(crate) const FOLDER_AMBIGUOUS: &str = "无法确定活动标签页，请在资源管理器中重新选择。";
pub(crate) const SELECTION_CHANGED: &str = "目录或选区已变化，请重新选择后再试。";
pub(crate) const MENU_TIMEOUT: &str = "读取选区超时，请等窗口响应后重试。";
pub(crate) const MENU_TARGET_CHANGED: &str = "无法确认原窗口，请回到原窗口重新呼出。";

/// 只用于填写搜索模板。轮盘仍保存完整网址，自定义参数不按主机名归并。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SearchSite {
    #[default]
    Google,
    GoogleHk,
}

impl SearchSite {
    pub(crate) const ALL: [Self; 2] = [Self::Google, Self::GoogleHk];

    pub(crate) fn template(self) -> &'static str {
        match self {
            Self::Google => DEFAULT_SEARCH,
            Self::GoogleHk => "https://www.google.com.hk/search?q=%s",
        }
    }

    pub(crate) fn host(self) -> &'static str {
        match self {
            Self::Google => "www.google.com",
            Self::GoogleHk => "www.google.com.hk",
        }
    }

    pub(crate) fn action(self) -> SelectionAction {
        SelectionAction::SearchOrOpenFile {
            url: self.template().into(),
        }
    }

    pub(crate) fn of(action: &SelectionAction) -> Option<Self> {
        let url = action.search_url()?;
        Self::ALL.into_iter().find(|site| site.template() == url)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum SelectionAction {
    SearchOrOpenFile { url: String },
    SearchPrefixOrOpenFile { url: String },
    OpenLinks {},
}

impl SelectionAction {
    pub(crate) fn search() -> Self {
        SearchSite::default().action()
    }

    pub(crate) fn search_url(&self) -> Option<&str> {
        match self {
            Self::SearchOrOpenFile { url } | Self::SearchPrefixOrOpenFile { url } => Some(url),
            Self::OpenLinks {} => None,
        }
    }

    /// 只换站点，保留搜索长度限制，不能因改网址而扩大发送范围。
    pub(crate) fn with_search_url(&self, url: String) -> Option<Self> {
        match self {
            Self::SearchOrOpenFile { .. } => Some(Self::SearchOrOpenFile { url }),
            Self::SearchPrefixOrOpenFile { .. } => Some(Self::SearchPrefixOrOpenFile { url }),
            Self::OpenLinks {} => None,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::SearchOrOpenFile { url } | Self::SearchPrefixOrOpenFile { url } => {
                search::validate_template(url)
            }
            Self::OpenLinks {} => Ok(()),
        }
    }

    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::SearchOrOpenFile { .. } => "搜索选中",
            Self::SearchPrefixOrOpenFile { .. } => "搜索前 128",
            Self::OpenLinks {} => "打开选中网址",
        }
    }

    pub(crate) fn keywords(&self) -> &'static str {
        match self {
            Self::SearchOrOpenFile { .. } => "选区 搜索选中 选中文字 文件 搜索或打开 Google",
            Self::SearchPrefixOrOpenFile { .. } => {
                "选区 搜索选中 前128 文字 文件 搜索或打开 Google"
            }
            Self::OpenLinks {} => "选区 打开网页 打开选中网址 链接 网址 多选 URL",
        }
    }

    pub(crate) fn detail(&self) -> String {
        match self {
            Self::SearchOrOpenFile { url } => format!("搜索选中 · {}", search_site(url)),
            Self::SearchPrefixOrOpenFile { url } => format!("搜索前 128 · {}", search_site(url)),
            Self::OpenLinks {} => "打开选中网址 · 多个先勾选".into(),
        }
    }

    pub(crate) fn description(&self) -> String {
        match self {
            Self::SearchOrOpenFile { url } => format!(
                "将选中文字发送到 {} 搜索。单个本地文档直接打开，目录、缺失文件或无法识别的路径不搜索。", search_site(url)
            ),
            Self::SearchPrefixOrOpenFile { url } => format!(
                "只将选区开头最多 128 个 UTF-16 单元发送到 {} 搜索。单个本地文档按完整路径打开，疑似路径不搜索。", search_site(url)
            ),
            Self::OpenLinks {} => "单个网址直接打开。多个先勾选，按原文顺序打开，最多 8 个。".into(),
        }
    }
}

fn search_site(template: &str) -> String {
    url::Url::parse(template)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .unwrap_or_else(|| "未设置搜索站点".into())
}

pub(crate) fn read_text(
    target: &ScriptTarget,
    token: &CancellationToken,
) -> Result<String, String> {
    use crate::selected_text_helper::{read, Overflow, ReadOptions};
    let result = read(
        target,
        ReadOptions {
            overflow: Overflow::Reject,
            max_utf16_units: omnitrigger_windows::MAX_SELECTION_UTF16_UNITS as u32,
        },
        token,
        None,
    )
    .map_err(|error| match error.code.as_str() {
        "selection_too_long" => "选区过长，请缩小选区后再触发。",
        _ => "无法读取原窗口的文字选区，请确认控件支持选区读取并保持窗口在前台。",
    })?;
    result["text"]
        .as_str()
        .filter(|_| result["truncated"] == false)
        .map(str::to_owned)
        .ok_or_else(|| "未获得完整选区，已取消操作。".into())
}

#[derive(Clone, Copy)]
pub(crate) enum FileUse {
    Search,
    FileMenu,
    CopyDraft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileSource {
    Folder,
    Desktop,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MenuSelection {
    source: FileSource,
    current_directory: Option<String>,
    pub(crate) paths: Vec<String>,
}

#[cfg(test)]
pub(crate) fn synthetic_menu_selection(
    directory: Option<&str>,
    paths: &[&str],
    desktop: bool,
) -> MenuSelection {
    MenuSelection {
        source: if desktop {
            FileSource::Desktop
        } else {
            FileSource::Folder
        },
        current_directory: directory.map(str::to_owned),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    }
}

fn file_source(
    usage: FileUse,
    process: &str,
    role: omnitrigger_core::WindowRole,
) -> Result<Option<FileSource>, &'static str> {
    use omnitrigger_core::WindowRole;
    // Desktop 也包含第三方桌面工具，不能据此去读另一个窗口的选区。
    if !process.eq_ignore_ascii_case("explorer.exe") {
        return Ok(None);
    }
    match (usage, role) {
        (_, WindowRole::Application) => Ok(Some(FileSource::Folder)),
        (FileUse::FileMenu | FileUse::CopyDraft, WindowRole::Desktop) => {
            Ok(Some(FileSource::Desktop))
        }
        (FileUse::FileMenu, WindowRole::Unknown) => Err(MENU_TARGET_CHANGED),
        (FileUse::CopyDraft, WindowRole::Unknown) => Err("无法确认选区所在的原窗口。"),
        _ => Ok(None),
    }
}

fn file_read_error(usage: FileUse, source: FileSource, code: &str) -> &'static str {
    match (usage, source, code) {
        (_, _, "selection_too_large") => TOO_MANY_FILES,
        (_, _, "unsupported_item") => FILES_REQUIRED,
        (FileUse::FileMenu, _, "target_changed") => MENU_TARGET_CHANGED,
        (FileUse::FileMenu, _, "selection_changed") => SELECTION_CHANGED,
        (FileUse::FileMenu, _, "timeout") => MENU_TIMEOUT,
        (_, FileSource::Desktop, _) => DESKTOP_UNCONFIRMED,
        (FileUse::FileMenu, _, "ambiguous_target") => FOLDER_AMBIGUOUS,
        (FileUse::FileMenu, _, _) => FOLDER_UNCONFIRMED,
        _ => "无法确认资源管理器的选区，请保持原窗口和选区后重试。",
    }
}

fn file_context(
    target: &ScriptTarget,
    token: &CancellationToken,
    usage: FileUse,
) -> Result<Option<(FileSource, serde_json::Value)>, String> {
    use crate::explorer_context_helper;
    let original = match usage {
        FileUse::FileMenu => MENU_TARGET_CHANGED,
        _ => ORIGINAL,
    };
    let info = target.info().map_err(|_| original)?;
    if !info.is_foreground {
        return Err(original.into());
    }
    let Some(source) = file_source(usage, &info.process_name, info.window_role)? else {
        return Ok(None);
    };
    let result = match source {
        FileSource::Folder => explorer_context_helper::read(target, token, None),
        FileSource::Desktop => explorer_context_helper::read_desktop_file_menu(target, token),
    }
    .map_err(|error| file_read_error(usage, source, &error.code))?;
    Ok(Some((source, result)))
}

/// None 表示该入口不读取这个窗口。空数组表示已核实没有选中项。
pub(crate) fn read_files(
    target: &ScriptTarget,
    token: &CancellationToken,
    usage: FileUse,
) -> Result<Option<Vec<String>>, String> {
    let Some((_, mut result)) = file_context(target, token, usage)? else {
        return Ok(None);
    };
    serde_json::from_value(result["selectedPaths"].take())
        .map(Some)
        .map_err(|_| "无法确认完整的文件选区。".into())
}

/// 受控读取已验证路径。虚拟目录和桌面的目录字段都可能为空，核对时仍须区分来源。
fn menu_selection(
    source: FileSource,
    mut value: serde_json::Value,
) -> Result<MenuSelection, String> {
    use serde_json::Value;
    let invalid = file_read_error(FileUse::FileMenu, source, "invalid_response");
    let current_directory = match value.get("currentDirectory") {
        Some(Value::Null) => None,
        Some(Value::String(path)) if source == FileSource::Folder => Some(path.clone()),
        _ => return Err(invalid.into()),
    };
    let paths = serde_json::from_value(value["selectedPaths"].take()).map_err(|_| invalid)?;
    Ok(MenuSelection {
        source,
        current_directory,
        paths,
    })
}

pub(crate) fn file_menu_selection(
    target: &ScriptTarget,
    token: &CancellationToken,
) -> Result<Option<MenuSelection>, String> {
    file_context(target, token, FileUse::FileMenu)?
        .map(|(source, value)| menu_selection(source, value))
        .transpose()
}

enum Event {
    Choose(Vec<Link>, Sender<Vec<usize>>),
    Done(Result<String, String>),
}

pub(crate) struct Run {
    pub(crate) id: u64,
    source: HitSource,
    target: ScriptTarget,
    cancel: CancellationToken,
    events: Receiver<Event>,
    window: Option<WindowHandle<picker::Picker>>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn choose(
    links: &[Link],
    events: &Sender<Event>,
    token: &CancellationToken,
) -> Result<Vec<usize>, String> {
    let (send, receive) = mpsc::channel();
    events
        .send(Event::Choose(links.to_vec(), send))
        .map_err(|_| "选择窗口已关闭。")?;
    while !token.is_cancelled() {
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(indices) => return Ok(indices),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    Ok(Vec::new())
}

fn submit_links(
    links: &[Link],
    indices: &[usize],
    token: &CancellationToken,
    mut open: impl FnMut(&str) -> Result<(), String>,
) -> Result<String, String> {
    if indices.iter().any(|i| *i >= links.len()) || indices.windows(2).any(|p| p[0] >= p[1]) {
        return Err("网页选择已失效，请重新触发。".into());
    }
    if indices.is_empty() {
        return Ok("已取消，没有打开网页。".into());
    }
    for (n, &index) in indices.iter().enumerate() {
        if token.is_cancelled() {
            return Ok(format!("已停止，已提交 {n} 个网页。"));
        }
        open(&links[index].url).map_err(|_| {
            format!(
                "已提交 {n} / {} 个网页，下一项结果未知，已停止。",
                indices.len()
            )
        })?;
    }
    Ok(format!("已提交 {} 个网页。", indices.len()))
}

fn check_original(target: &ScriptTarget, token: &CancellationToken) -> Result<(), String> {
    if token.is_cancelled() {
        return Err("已取消选区操作。".into());
    }
    target.ensure_foreground().map_err(|_| ORIGINAL.into())
}

fn execute(
    action: SelectionAction,
    target: ScriptTarget,
    events: &Sender<Event>,
    token: &CancellationToken,
) -> Result<String, String> {
    check_original(&target, token)?;
    match &action {
        SelectionAction::SearchOrOpenFile { url }
        | SelectionAction::SearchPrefixOrOpenFile { url } => {
            let resolve_text = if matches!(action, SelectionAction::SearchPrefixOrOpenFile { .. }) {
                search::resolve_prefix
            } else {
                search::resolve
            };
            let destination = match read_files(&target, token, FileUse::Search)? {
                None => resolve_text(&read_text(&target, token)?, url)?,
                Some(paths) => {
                    let [path] = paths.as_slice() else {
                        return Err("请在资源管理器中只选一个本地文件。".into());
                    };
                    let result = search::resolve(path, url)?;
                    if !matches!(result, Destination::File(_)) {
                        return Err("无法确认文件类型，已取消。".into());
                    }
                    result
                }
            };
            let (address, receipt) = match destination {
                Destination::File(path) => {
                    if !matches!(
                        omnitrigger_windows::stat_local_path(&path, || Ok(())),
                        Ok(omnitrigger_windows::LocalPathKind::File)
                    ) {
                        return Err("文件已变化或无法访问，未打开或搜索。".into());
                    }
                    (path, "已向系统提交打开文件请求。")
                }
                Destination::Web(url) => (url, "已向系统提交网页搜索请求。"),
            };
            check_original(&target, token)?;
            omnitrigger_windows::open_target(&address)
                .map_err(|_| "系统未确认打开请求，未重试。")?;
            Ok(receipt.into())
        }
        SelectionAction::OpenLinks {} => {
            let links = links::extract(&read_text(&target, token)?)?;
            check_original(&target, token)?;
            // 弹窗会改变前台。确认后只提交用户勾选的快照，不再抓取前台或重读选区。
            let indices = if links.len() == 1 {
                vec![0]
            } else {
                choose(&links, events, token)?
            };
            submit_links(&links, &indices, token, omnitrigger_windows::open_target)
        }
    }
}

impl Run {
    fn start(
        id: u64,
        action: SelectionAction,
        original: Option<ShortcutTarget>,
        source: HitSource,
    ) -> Result<Self, String> {
        action.validate()?;
        let target = ScriptTarget::capture(original.ok_or(ORIGINAL)?).map_err(|_| ORIGINAL)?;
        if target.snapshot().map_err(|_| ORIGINAL)?.process_id == std::process::id() {
            return Err(ORIGINAL.into());
        }
        let (send, events) = mpsc::channel();
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        std::thread::Builder::new()
            .name("reflex-selection".into())
            .spawn(move || {
                let result = execute(action, target, &send, &token);
                let _ = send.send(Event::Done(result));
            })
            .map_err(|_| "未能启动选区操作。")?;
        Ok(Self {
            id,
            source,
            target,
            cancel,
            events,
            window: None,
        })
    }

    fn open_picker(
        &mut self,
        links: Vec<Link>,
        reply: Sender<Vec<usize>>,
        cx: &mut App,
    ) -> Result<(), String> {
        check_original(&self.target, &self.cancel)?;
        let handle = picker::open(links, reply, cx)?;
        self.window = Some(handle);
        let hwnd = handle
            .update(cx, |_, window, _| {
                match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                    _ => None,
                }
            })
            .ok()
            .flatten();
        if let Some(hwnd) = hwnd {
            let target = self.target;
            let token = self.cancel.clone();
            // 在当前 GPUI 借用结束后请求激活，已经切换到第三个窗口时不抢回焦点。
            cx.spawn(async move |_| {
                if !token.is_cancelled() && target.ensure_foreground().is_ok() {
                    let _ = omnitrigger_windows::activate_panel_window(hwnd);
                }
            })
            .detach();
        }
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn cancel_selection(&self, id: Option<u64>) {
        if let Some(run) = &self.selection_run {
            if id.is_none_or(|id| id == run.id) {
                run.cancel.cancel();
            }
        }
    }

    pub(crate) fn dispatch_selection(
        &mut self,
        id: u64,
        action: SelectionAction,
        target: Option<ShortcutTarget>,
        source: HitSource,
        cx: &mut Context<Self>,
    ) {
        let result = if self.selection_run.is_some() {
            Err("上一次选区操作还未结束。".into())
        } else {
            Run::start(id, action, target, source)
        };
        let message = match result {
            Ok(run) => {
                self.selection_run = Some(run);
                self.action_error = None;
                "正在读取原窗口选区…".into()
            }
            Err(message) => {
                if matches!(source, HitSource::Wheel | HitSource::Input) {
                    self.show_toast(Vec::new(), message.clone(), source, cx);
                }
                self.action_error = Some((id, message.clone()));
                message
            }
        };
        self.record_action_status(id, message);
        cx.notify();
    }

    pub(crate) fn poll_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(run) = self.selection_run.as_mut() else {
            return false;
        };
        let result = match run.events.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("选区操作意外中断，请先核对结果。".into()),
            Ok(Event::Done(result)) => result,
            Ok(Event::Choose(links, reply)) => match run.open_picker(links, reply, cx) {
                Ok(()) => {
                    let id = run.id;
                    self.record_action_status(id, "请勾选要打开的网页。".into());
                    return true;
                }
                Err(reason) => Err(reason),
            },
        };
        let Some(run) = self.selection_run.take() else {
            return false;
        };
        if let Some(window) = run.window {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        if self
            .action_error
            .as_ref()
            .is_some_and(|(id, _)| *id == run.id)
        {
            self.action_error = None;
        }
        let message = match result {
            Ok(message) => message,
            Err(_) if run.cancel.is_cancelled() => "已停止选区操作，已提交的请求不会撤回。".into(),
            Err(message) => {
                self.action_error = Some((run.id, message.clone()));
                self.show_toast(Vec::new(), message.clone(), run.source, cx);
                message
            }
        };
        self.record_action_status(run.id, message);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActionSpec;
    use serde_json::json;

    #[test]
    fn menu_selection_keeps_the_source_directory_and_complete_ordered_selection() {
        let paths = [r"C:\sample\b", r"C:\sample\a"];
        let selected = menu_selection(
            FileSource::Folder,
            json!({"currentDirectory":r"C:\sample","selectedPaths":paths}),
        )
        .unwrap();
        assert_eq!(
            selected,
            synthetic_menu_selection(Some(r"C:\sample"), &paths, false)
        );
        assert_ne!(
            selected,
            synthetic_menu_selection(Some(r"C:\other"), &paths, false)
        );
        assert_ne!(
            selected,
            synthetic_menu_selection(Some(r"C:\sample"), &[paths[1], paths[0]], false)
        );

        let empty = json!({"currentDirectory":null,"selectedPaths":[]});
        let desktop = menu_selection(FileSource::Desktop, empty.clone()).unwrap();
        assert_eq!(desktop, synthetic_menu_selection(None, &[], true));
        assert_ne!(desktop, menu_selection(FileSource::Folder, empty).unwrap());
    }

    #[test]
    fn incomplete_selection_never_becomes_an_empty_menu_or_echoes_private_data() {
        for value in [
            json!({"selectedPaths":[]}),
            json!({"currentDirectory":null}),
            json!({"currentDirectory":null,"selectedPaths":null}),
            json!({"currentDirectory":null,"selectedPaths":[r"C:\PRIVATE",42]}),
        ] {
            assert_eq!(
                menu_selection(FileSource::Folder, value).unwrap_err(),
                FOLDER_UNCONFIRMED
            );
        }
        let physical = json!({"currentDirectory":r"C:\PRIVATE","selectedPaths":[]});
        assert_eq!(
            menu_selection(FileSource::Desktop, physical).unwrap_err(),
            DESKTOP_UNCONFIRMED
        );
    }

    #[test]
    fn detailed_selection_failures_are_specific_to_the_file_menu() {
        use FileSource::{Desktop, Folder};
        use FileUse::{CopyDraft, FileMenu, Search};
        for (code, message) in [
            ("timeout", MENU_TIMEOUT),
            ("target_changed", MENU_TARGET_CHANGED),
            ("selection_changed", SELECTION_CHANGED),
            ("selection_too_large", TOO_MANY_FILES),
            ("unsupported_item", FILES_REQUIRED),
        ] {
            for source in [Desktop, Folder] {
                assert_eq!(file_read_error(FileMenu, source, code), message);
            }
        }
        assert_eq!(
            file_read_error(FileMenu, Folder, "ambiguous_target"),
            FOLDER_AMBIGUOUS
        );
        assert_eq!(
            file_read_error(FileMenu, Desktop, "ambiguous_target"),
            DESKTOP_UNCONFIRMED
        );
        assert_eq!(
            file_read_error(FileMenu, Folder, r"C:\PRIVATE"),
            FOLDER_UNCONFIRMED
        );
        for usage in [Search, CopyDraft] {
            assert_eq!(
                file_read_error(usage, Folder, "timeout"),
                "无法确认资源管理器的选区，请保持原窗口和选区后重试。"
            );
            assert_eq!(
                file_read_error(usage, Desktop, "selection_changed"),
                DESKTOP_UNCONFIRMED
            );
        }
    }

    #[test]
    fn desktop_access_is_limited_to_file_menu_and_explicit_copy_drafts() {
        use omnitrigger_core::WindowRole::{Application, Desktop, Taskbar, Unknown};
        use FileUse::{CopyDraft, FileMenu, Search};
        for usage in [FileMenu, CopyDraft, Search] {
            assert_eq!(
                file_source(usage, "Explorer.EXE", Application),
                Ok(Some(FileSource::Folder))
            );
            assert_eq!(file_source(usage, "explorer.exe", Taskbar), Ok(None));
            assert_eq!(file_source(usage, "desktopmgr.exe", Desktop), Ok(None));
            assert_eq!(file_source(usage, "chrome.exe", Application), Ok(None));
        }
        assert_eq!(
            file_source(FileMenu, "Explorer.EXE", Desktop),
            Ok(Some(FileSource::Desktop))
        );
        assert!(file_source(FileMenu, "explorer.exe", Unknown).is_err());
        assert_eq!(
            file_source(CopyDraft, "explorer.exe", Desktop),
            Ok(Some(FileSource::Desktop))
        );
        assert!(file_source(CopyDraft, "explorer.exe", Unknown).is_err());
        assert_eq!(file_source(Search, "explorer.exe", Desktop), Ok(None));
        assert_eq!(file_source(Search, "explorer.exe", Unknown), Ok(None));
    }

    #[test]
    fn strict_actions_round_trip_without_captured_text_or_an_implicit_target() {
        for value in [
            json!({"kind":"selection","operation":"open_links"}),
            json!({"kind":"selection","operation":"search_or_open_file","url":DEFAULT_SEARCH}),
        ] {
            let spec: ActionSpec = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(serde_json::to_value(&spec).unwrap(), value);
            let ActionSpec::Selection(action) = spec else {
                panic!()
            };
            assert!(action.validate().is_ok());
            assert_eq!(
                Run::start(4, action, None, HitSource::Input)
                    .err()
                    .as_deref(),
                Some(ORIGINAL)
            );
        }
        for invalid in [
            json!({"kind":"selection","operation":"open_links","text":"hidden"}),
            json!({"kind":"selection","operation":"search_or_open_file"}),
            json!({"kind":"selection","operation":"run"}),
        ] {
            assert!(serde_json::from_value::<ActionSpec>(invalid).is_err());
        }
    }

    #[test]
    fn picker_indices_are_checked_before_any_submission_and_never_reordered() {
        let links = links::extract("https://a.test https://b.test https://c.test").unwrap();
        let token = CancellationToken::new();
        for invalid in [vec![3], vec![0, 4], vec![0, 0], vec![2, 1]] {
            assert!(submit_links(&links, &invalid, &token, |_| panic!()).is_err());
        }
        assert!(submit_links(&links, &[], &token, |_| panic!()).is_ok());
        let mut opened = Vec::new();
        submit_links(&links, &[0, 2], &token, |url| {
            opened.push(url.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(opened, ["https://a.test/", "https://c.test/"]);
    }

    #[test]
    fn cancelled_or_failed_submissions_never_retry_or_echo_addresses() {
        let links = links::extract("https://a.test https://b.test https://c.test").unwrap();
        let token = CancellationToken::new();
        let mut calls = 0;
        let reason = submit_links(&links, &[0, 1, 2], &token, |url| {
            calls += 1;
            if calls == 2 {
                return Err(url.into());
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(calls, 2);
        assert!(!reason.contains(".test"));
        assert!(reason.contains("1 / 3"));
        let mut opened = 0;
        submit_links(&links, &[0, 2], &token, |_| {
            token.cancel();
            opened += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(opened, 1);
    }

    #[test]
    fn dismissing_picker_always_preserves_the_empty_result() {
        let links = links::extract("https://a.test https://b.test").unwrap();
        std::thread::scope(|threads| {
            let (tx, rx) = mpsc::channel();
            threads.spawn(move || {
                let Event::Choose(_, reply) = rx.recv().unwrap() else {
                    panic!()
                };
                drop(reply);
            });
            assert!(choose(&links, &tx, &CancellationToken::new())
                .unwrap()
                .is_empty());
        });
    }
}
