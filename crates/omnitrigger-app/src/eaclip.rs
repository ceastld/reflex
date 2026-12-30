//! EaClip 只通过宿主的本机接口接收动作。启动宿主和提交动作是两件事。
pub(crate) mod collect_copy;
#[cfg(test)]
mod connection_tests;
mod file_menu;
mod health;
mod link_review;
mod package;
pub(crate) mod page_link;
mod registered;
mod running_host;
pub(crate) mod shortcuts;
mod ui;
pub(crate) use package::{installed, prepare, Operation, Prepared};
pub(crate) use running_host::saved_routes;

use omnitrigger_windows::{local_listener_owner, ScriptTarget};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(crate) const ID: &str = "eaclip";
pub(crate) const GROUP: &str = "eaclip/window";
pub(crate) const LINK_GROUP: &str = "eaclip/link";
const PORT: u16 = 28965;
const EXE: &str = "cliphost-app.exe";
pub(crate) const EDIT_PENDING: &str = "请先在 EaClip 中保存或取消编辑，再从其他窗口使用此动作。";
pub(crate) const PATHS_INVALID: &str = "无法完整传递已选路径，请减少选择后重试。";
pub(crate) const MENU_WRONG_WINDOW: &str = "请在目标窗口中触发文件菜单。";
pub(crate) const PATH_DELIMITER: &str =
    "路径包含分号或末尾空白，无法准确传递，已取消整个文件菜单请求。";
pub(crate) const ACCESS_DENIED: &str = "EaClip 拒绝本机访问，请检查用户和权限设置。";
pub(crate) const INCOMPATIBLE: &str = "EaClip 未接受该动作，请检查版本。";
pub(crate) const HOST_BUSY: &str = "EaClip 仍在忙，本次未提交。请稍后重试。";
pub(crate) const CLIP_SHOW_VERSION: &str =
    "未确认 EaClip 为 0.34.13 或更新的 GPUI 版，未请求切页。";
pub(crate) const NEW_NOTE_VERSION: &str =
    "为保护未保存的草稿，新建笔记需要 EaClip 0.34.13 或更新的 GPUI 版。请核对运行版本。";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Verb {
    ClipToggle,
    ClipShow,
    SearchToggle,
    NewNote,
    SearchFavorites,
    OpenFavorites,
    FileMenu,
    Bookmarks,
    Reopen,
    CollectSelection,
    CollectCopy,
    CollectPage,
    SavePageLink,
    SaveSelectedLink,
    SaveTypedLink,
    SaveSelectedFiles,
    ReopenList,
    ClipboardMenu,
    WindowMenu,
    SearchClipboard,
    TextMenu,
}

pub(crate) const HISTORY_VERBS: [Verb; 2] = [Verb::ClipToggle, Verb::SearchToggle];

pub(crate) const WHEEL_VERBS: [Verb; 19] = [
    Verb::NewNote,
    Verb::SearchFavorites,
    Verb::OpenFavorites,
    Verb::FileMenu,
    Verb::Bookmarks,
    Verb::Reopen,
    Verb::CollectSelection,
    Verb::CollectPage,
    Verb::SavePageLink,
    Verb::CollectCopy,
    Verb::SaveSelectedLink,
    Verb::ReopenList,
    Verb::ClipShow,
    Verb::SaveSelectedFiles,
    Verb::SaveTypedLink,
    Verb::ClipboardMenu,
    Verb::WindowMenu,
    Verb::SearchClipboard,
    Verb::TextMenu,
];

impl Verb {
    pub(crate) fn menu_query(query: &str) -> Option<Self> {
        let query = query.trim();
        if query == "剪贴板菜单" || query.eq_ignore_ascii_case("jtbcd") {
            Some(Self::ClipboardMenu)
        } else if query == "窗口菜单" || query.eq_ignore_ascii_case("ckcd") {
            Some(Self::WindowMenu)
        } else if query == "文本菜单" || query.eq_ignore_ascii_case("wbcd") {
            Some(Self::TextMenu)
        } else {
            None
        }
    }

    pub(crate) fn is_category_menu(self) -> bool {
        matches!(
            self,
            Self::ClipboardMenu | Self::WindowMenu | Self::TextMenu
        )
    }

    /// 这些入口只把经过核对的窗口传给 EaClip，不在 Reflex 中读取内容。
    pub(crate) fn is_window_entry(self) -> bool {
        self.is_clipboard() || self.is_category_menu() || self == Self::SearchClipboard
    }

    /// 触发面板与普通快搜共用的精确别名。是否可用由各入口按当前配置核对。
    pub(crate) fn panel_query(query: &str) -> Option<Self> {
        let query = query.trim();
        if matches!(query, "文件菜单" | "打开文件菜单")
            || query.eq_ignore_ascii_case("wjcd")
            || query.eq_ignore_ascii_case("wenjiancaidan")
        {
            Some(Self::FileMenu)
        } else if matches!(
            query,
            "剪贴板" | "独立剪贴板" | "剪贴板历史" | "切换剪贴板历史"
        ) || query.eq_ignore_ascii_case("jtb")
            || query.eq_ignore_ascii_case("jiantieban")
        {
            Some(Self::ClipToggle)
        } else if matches!(query, "打开剪贴板" | "打开剪贴板历史")
            || query.eq_ignore_ascii_case("dkjtb")
        {
            Some(Self::ClipShow)
        } else if matches!(query, "搜索剪贴板" | "剪贴板搜索" | "搜索剪贴板历史")
            || query.eq_ignore_ascii_case("ssjtb")
            || query.eq_ignore_ascii_case("jtbss")
        {
            Some(Self::SearchClipboard)
        } else {
            None
        }
    }

    /// 完整别名也用于识别面板中需要用户明确选择的旧卡。只有页眉支持的动作能直接回车。
    pub(crate) fn exact_query(query: &str) -> Option<Self> {
        Self::panel_query(query)
            .or_else(|| Self::menu_query(query))
            .or_else(|| Self::collection_query(query))
            .or_else(|| match query.trim().to_ascii_lowercase().as_str() {
                "聚合搜索" | "切换聚合搜索" | "jhss" => Some(Self::SearchToggle),
                "收藏网页链接" | "wysc" => Some(Self::SavePageLink),
                "收藏选中网址" | "xzlj" => Some(Self::SaveSelectedLink),
                "新建笔记" | "xjbj" => Some(Self::NewNote),
                "搜索收藏" | "sssc" => Some(Self::SearchFavorites),
                "打开收藏" | "dksc" => Some(Self::OpenFavorites),
                "书签菜单" | "sqcd" => Some(Self::Bookmarks),
                "重开列表" | "cklb" => Some(Self::ReopenList),
                _ => None,
            })
    }

    /// 不得在只读入口不可用时改为发送复制命令。
    pub(crate) fn collection_query(query: &str) -> Option<Self> {
        let query = query.trim();
        if matches!(query, "选中收藏" | "只读文字收藏") || query.eq_ignore_ascii_case("xzsc")
        {
            Some(Self::CollectSelection)
        } else if query == "复制选区收藏" || query.eq_ignore_ascii_case("fzsc") {
            Some(Self::CollectCopy)
        } else if query == "收藏选中文件" || query.eq_ignore_ascii_case("wjsc") {
            Some(Self::SaveSelectedFiles)
        } else if query == "手动收藏网址" || query.eq_ignore_ascii_case("sdscwz") {
            Some(Self::SaveTypedLink)
        } else {
            None
        }
    }

    /// 这些日常快搜入口只需本机宿主。安装路径等诊断信息只在扩展页显示。
    pub(crate) fn is_local_shortcut(reference: &crate::plugins::PluginActionRef) -> bool {
        matches!(
            Self::from_reference(reference),
            Some(
                Self::FileMenu
                    | Self::ClipboardMenu
                    | Self::WindowMenu
                    | Self::TextMenu
                    | Self::SearchClipboard
                    | Self::ClipToggle
                    | Self::ClipShow
                    | Self::SearchToggle
                    | Self::NewNote
                    | Self::SearchFavorites
                    | Self::OpenFavorites
                    | Self::SaveSelectedLink
                    | Self::SaveTypedLink
                    | Self::SaveSelectedFiles
                    | Self::CollectSelection
                    | Self::CollectCopy
            )
        )
    }

    /// 已保存动作只在引用与内置清单完全一致时显示短名。历史动作不参与轮盘同名预选。
    pub(crate) fn from_reference(reference: &crate::plugins::PluginActionRef) -> Option<Self> {
        HISTORY_VERBS
            .into_iter()
            .chain(WHEEL_VERBS)
            .find(|verb| reference.action_id == verb.id())
            .filter(|verb| *reference == crate::plugins::PluginActionRef::eaclip(*verb))
    }

    pub(crate) fn from_wheel_action(reference: &crate::plugins::PluginActionRef) -> Option<Self> {
        WHEEL_VERBS
            .into_iter()
            .find(|verb| reference.plugin_id == ID && reference.action_id == verb.id())
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::ClipToggle => "clip-toggle",
            Self::ClipShow => "clip-show",
            Self::SearchToggle => "search-toggle",
            Self::NewNote => "new-note",
            Self::SearchFavorites => "search-favorites",
            Self::OpenFavorites => "open-favorites",
            Self::FileMenu => "file-menu",
            Self::Bookmarks => "bookmarks",
            Self::Reopen => "reopen",
            Self::CollectSelection => "collect-selection",
            Self::CollectCopy => "collect-copy",
            Self::CollectPage => "collect-page",
            Self::SavePageLink => "save-page-link",
            Self::SaveSelectedLink => "save-selected-link",
            Self::SaveTypedLink => "save-typed-link",
            Self::SaveSelectedFiles => "save-selected-files",
            Self::ReopenList => "reopen-list",
            Self::ClipboardMenu => "clipboard-menu",
            Self::WindowMenu => "window-menu",
            Self::SearchClipboard => "search-clipboard",
            Self::TextMenu => "text-menu",
        }
    }

    pub(crate) fn wheel_label(self) -> &'static str {
        match self {
            Self::ClipToggle => "剪贴板历史",
            Self::ClipShow => "打开剪贴板历史",
            Self::SearchToggle => "聚合搜索",
            Self::NewNote => "新建笔记",
            Self::SearchFavorites => "搜索收藏",
            Self::OpenFavorites => "打开收藏",
            Self::FileMenu => "文件菜单",
            Self::Bookmarks => "书签菜单",
            Self::Reopen => "重开",
            Self::CollectSelection => "选中收藏",
            Self::CollectCopy => "复制选区收藏",
            Self::CollectPage => "网页收藏",
            Self::SavePageLink => "收藏网页链接",
            Self::SaveSelectedLink => "收藏选中网址",
            Self::SaveTypedLink => "手动收藏网址",
            Self::SaveSelectedFiles => "收藏选中文件",
            Self::ReopenList => "重开列表",
            Self::ClipboardMenu => "剪贴板菜单",
            Self::WindowMenu => "窗口菜单",
            Self::SearchClipboard => "搜索剪贴板",
            Self::TextMenu => "文本菜单",
        }
    }

    pub(crate) fn opens_draft(self) -> bool {
        matches!(
            self,
            Self::NewNote | Self::CollectSelection | Self::CollectPage | Self::CollectCopy
        )
    }

    pub(crate) fn reviews_favorite(self) -> bool {
        matches!(
            self,
            Self::SavePageLink
                | Self::SaveSelectedLink
                | Self::SaveSelectedFiles
                | Self::SaveTypedLink
        )
    }

    /// 这两类收藏由 Reflex 通过本机浏览器连接器读取前台网页。
    pub(crate) fn needs_page_connector(self) -> bool {
        matches!(self, Self::CollectPage | Self::SavePageLink)
    }

    pub(crate) fn is_clipboard(self) -> bool {
        matches!(self, Self::ClipToggle | Self::ClipShow)
    }

    pub(crate) fn clipboard_hint(self) -> Option<&'static str> {
        match self {
            Self::ClipToggle => Some("切换剪贴板历史。窗口已展开并处于活动状态时会收起。"),
            Self::ClipShow => {
                Some("从收藏切到历史，已打开时保持显示。需 EaClip 0.34.13 或更新的 GPUI 版。")
            }
            _ => None,
        }
    }

    pub(crate) fn needs_target(self) -> bool {
        matches!(
            self,
            Self::CollectSelection
                | Self::CollectPage
                | Self::FileMenu
                | Self::ClipboardMenu
                | Self::WindowMenu
                | Self::SearchClipboard
                | Self::TextMenu
                | Self::SavePageLink
                | Self::SaveSelectedLink
                | Self::SaveSelectedFiles
                | Self::CollectCopy
        )
    }

    fn check_origin(self, origin_pid: u32, host_pid: u32) -> Result<(), String> {
        if origin_pid == host_pid && self.is_category_menu() {
            return Err("请从 EaClip 以外的窗口打开菜单。".into());
        }
        if origin_pid == host_pid && self == Self::SearchClipboard {
            return Err("请从需要粘贴的窗口搜索剪贴板。".into());
        }
        // 部分宿主版本会用新导航替换编辑框。避免从框内再次触发这两个入口。
        if origin_pid == host_pid && matches!(self, Self::NewNote | Self::OpenFavorites) {
            return Err(EDIT_PENDING.into());
        }
        Ok(())
    }

    fn request_handle(self, hwnd: usize, origin_pid: u32, host_pid: u32) -> usize {
        // 菜单和剪贴板可能把选择结果送回原窗口。传 0 会让宿主重新选取当时的前台。
        if origin_pid == host_pid || (origin_pid == std::process::id() && !self.is_window_entry()) {
            0
        } else {
            hwnd
        }
    }

    fn request(self, hwnd: usize, text: Option<&str>) -> Result<Value, String> {
        let line = match (self, text) {
            // 不指定页签时，启用“记住页签”的宿主可能会回到收藏页。
            (Self::ClipToggle, None) => "clip toggle --tab clip".into(),
            // 收藏和历史共用窗口。toggle 可能直接收起收藏，show 才会请求切页。
            (Self::ClipShow, None) => "clip show --tab clip".into(),
            (Self::SearchToggle, None) => "search show_or_hide".into(),
            // 不使用默认的剪贴板来源。空白草稿必须明确指定 text 且不传正文。
            (Self::NewNote, None) => "collect text".into(),
            (Self::SearchFavorites, None) => "search favor".into(),
            (Self::SearchClipboard, None) if hwnd != 0 => "search clip".into(),
            (Self::SearchClipboard, _) => return Err("无法核对剪贴板搜索的原窗口或参数。".into()),
            (Self::OpenFavorites, None) => "favor show --focus-search".into(),
            (Self::FileMenu, None) => "menu file".into(),
            (Self::ClipboardMenu, None) if hwnd != 0 => "menu clipboard".into(),
            (Self::WindowMenu, None) if hwnd != 0 => "menu window".into(),
            (Self::TextMenu, None) if hwnd != 0 => "menu text".into(),
            (Self::ClipboardMenu | Self::WindowMenu | Self::TextMenu, _) => {
                return Err("无法核对菜单的原窗口或参数。".into())
            }
            (Self::Bookmarks, None) => "menu bookmarks".into(),
            (Self::Reopen, None) => "menu reopen".into(),
            (Self::ReopenList, None) => "menu reopen --show true".into(),
            (Self::CollectCopy, None) if hwnd != 0 => "collect clip".into(),
            (Self::CollectSelection | Self::CollectPage, Some(text)) if hwnd != 0 => {
                draft_line(text)?
            }
            _ => return Err("请从原目标窗口触发收藏。".into()),
        };
        Ok(host_request(hwnd, line))
    }
}

fn host_request(hwnd: usize, line: String) -> Value {
    json!({"line":line,"context":{"targetWindowHandle":hwnd,"isAutomaticRun":false,"triggerType":0}})
}

fn file_menu_request(hwnd: usize, paths: Vec<String>) -> Result<Value, String> {
    if hwnd == 0 {
        return Err("无法确认文件菜单的原窗口。".into());
    }
    if paths.is_empty() {
        return Verb::FileMenu.request(hwnd, None);
    }
    let context = omnitrigger_windows::ExplorerContextSnapshot {
        current_directory: None,
        selected_paths: paths,
    };
    omnitrigger_windows::validate_explorer_context(&context).map_err(|_| PATHS_INVALID)?;
    // EaClip 在解码单个 --files 参数后按分号切分，并去掉每项首尾空白。
    if context
        .selected_paths
        .iter()
        .any(|p| p.contains(';') || p.trim() != p)
    {
        return Err(PATH_DELIMITER.into());
    }
    Ok(host_request(
        hwnd,
        with_argument("menu file --files", &context.selected_paths.join(";")),
    ))
}

fn draft_line(text: &str) -> Result<String, String> {
    if text.trim().is_empty() || text.contains('\0') {
        return Err("没有可收藏的文本。".into());
    }
    if text.encode_utf16().count() > omnitrigger_windows::MAX_SELECTION_UTF16_UNITS {
        return Err("收藏内容超过 8192 个 UTF-16 单元，请缩小选区。".into());
    }
    Ok(with_argument("collect text --data", text))
}

/// EaClip 的本机接口按 CommandLineToArgvW 解析 line。正文只放在请求体的一个参数中。
fn with_argument(prefix: &str, text: &str) -> String {
    let mut line = format!("{prefix} \"");
    let mut slashes = 0;
    for c in text.chars() {
        if c == '\\' {
            slashes += 1;
        } else {
            if c == '"' {
                slashes = slashes * 2 + 1;
            }
            line.extend(std::iter::repeat_n('\\', slashes));
            slashes = 0;
            line.push(c);
        }
    }
    line.extend(std::iter::repeat_n('\\', slashes * 2));
    line.push('"');
    line
}

fn root() -> Result<PathBuf, String> {
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("未找到本机程序目录。")?)
        .join("Programs")
        .join("ClipHostRust");
    if !crate::plugin_install::local_install_path(&path) {
        return Err("EaClip 需要普通本机目录。".into());
    }
    crate::plugin_install::ensure_plain_ancestors(&path)?;
    Ok(path)
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .new_agent()
}

fn local_url(route: &str) -> String {
    format!("http://127.0.0.1:{PORT}/api/{route}")
}

#[derive(PartialEq, Eq)]
struct Peer {
    pid: u32,
    registration: Option<registered::Registration>,
}

/// 安装、冷启动和更新退出只认标准发行版。
fn owner(dir: &Path) -> Result<Option<Peer>, String> {
    listener(dir, false)
}

fn listener(dir: &Path, allow_registered: bool) -> Result<Option<Peer>, String> {
    let Some((pid, path)) = local_listener_owner(PORT).map_err(|e| {
        format!("无法核对 EaClip 进程，请确认两个程序在同一 Windows 会话中运行。{e}")
    })?
    else {
        return Ok(None);
    };
    let expected = dir.join(EXE);
    crate::plugin_install::ensure_plain_ancestors(&expected)?;
    let registration = if same_program(&path, &expected) {
        None
    } else if allow_registered {
        Some(registered::Registration::load(dir, &path)?)
    } else {
        return Err("当前监听方不是标准安装的 EaClip，无法安装或更新。请先从托盘退出。".into());
    };
    Ok(Some(Peer { pid, registration }))
}

fn same_program(actual: &Path, expected: &Path) -> bool {
    let folded = |component: std::path::Component<'_>| component.as_os_str().to_ascii_lowercase();
    actual
        .components()
        .map(folded)
        .eq(expected.components().map(folded))
}

struct Host {
    client: ureq::Agent,
    peer: Peer,
    dir: PathBuf,
}

impl Host {
    fn new(dir: &Path, peer: Peer) -> Self {
        Self {
            client: client(),
            peer,
            dir: dir.to_owned(),
        }
    }

    fn check_owner(&self) -> Result<(), String> {
        let current = listener(&self.dir, self.peer.registration.is_some())?;
        if current.as_ref() != Some(&self.peer) {
            return Err("EaClip 实例或登记已切换，未发送命令。".into());
        }
        Ok(())
    }

    fn get<T: serde::de::DeserializeOwned>(&self, route: &str) -> Result<T, String> {
        let mut response = self
            .client
            .get(local_url(route))
            .call()
            .map_err(|_| "无法连接 EaClip 本机接口，请检查其运行状态。")?;
        if response.status() != 200 {
            return Err("EaClip 本机接口未就绪。".into());
        }
        response
            .body_mut()
            .with_config()
            .limit(16 * 1024)
            .read_json()
            .map_err(|_| "EaClip 的状态回执无效。".into())
    }

    fn health(&self) -> Result<health::State, String> {
        let data = self.get("health")?;
        let state = health::validate(&data, self.peer.pid, self.peer.registration.is_some())?;
        self.check_owner()?;
        if let Some(entry) = self
            .peer
            .registration
            .as_ref()
            .filter(|_| state == health::State::Ready)
        {
            entry.check_paths(self.get("health/data-paths")?)?;
            self.check_owner()?;
        }
        Ok(state)
    }

    fn ready(&self) -> Result<bool, String> {
        self.ready_checked(&|| Ok(()))
    }

    fn ready_checked(&self, current: &dyn Fn() -> Result<(), String>) -> Result<bool, String> {
        // 已连接后的二次检查和诊断只给锁竞争留一个短窗口，不重新等待启动。
        let mut retries = 2;
        health::when_free(
            current,
            || self.health(),
            || {
                if retries == 0 {
                    return Err(HOST_BUSY.into());
                }
                retries -= 1;
                std::thread::sleep(Duration::from_millis(50));
                Ok(())
            },
        )
    }

    fn send(&self, route: &str, body: Value) -> Result<(), String> {
        self.send_checked(route, body, || Ok(()))
    }

    fn send_checked(
        &self,
        route: &str,
        body: Value,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if self.peer.registration.is_some() && route != "host/verb" {
            return Err("不能向 EaClip 开发宿主发送管理命令。".into());
        }
        self.check_owner()?;
        if route == "host/verb" {
            omnitrigger_windows::allow_host_foreground(self.peer.pid);
        }
        // 切换命令非幂等。提交后超时、断连或回执不明均不重发。
        check()?;
        let response = self.client.post(local_url(route)).send_json(body);
        receipt(response)
    }
}

/// 仅供诊断命令检查已运行的服务，不启动程序或发送动作。
pub(crate) fn check_running() -> Result<Value, String> {
    let dir = root()?;
    let peer = listener(&dir, true)?.ok_or("未发现正在运行的 EaClip。")?;
    let host = Host::new(&dir, peer);
    if !host.ready()? {
        return Err("EaClip 窗口尚未就绪。".into());
    }
    Ok(running_host::read(&host))
}

pub(crate) const UNCONFIRMED: &str = "EaClip 命令结果未知，未重复发送。";

fn receipt(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(), String> {
    let unknown = UNCONFIRMED;
    let mut response = result.map_err(|_| unknown)?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 => return Err(ACCESS_DENIED.into()),
        400 => return Err(INCOMPATIBLE.into()),
        _ => return Err(unknown.into()),
    }
    let data: Value = response
        .body_mut()
        .with_config()
        .limit(16 * 1024)
        .read_json()
        .map_err(|_| unknown)?;
    if data["ok"] == true {
        Ok(())
    } else {
        Err(unknown.into())
    }
}

fn launch(dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(dir.join(EXE));
    cmd.current_dir(dir)
        .arg("--background")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000);
    cmd.spawn()
        .map(drop)
        .map_err(|e| format!("EaClip 后台启动失败，请检查运行权限。{e}"))
}

fn connect(dir: &Path) -> Result<Host, String> {
    connect_checked(dir, &|| Ok(()))
}

fn connect_checked(dir: &Path, current: &dyn Fn() -> Result<(), String>) -> Result<Host, String> {
    connect_host(dir, true, current)
}

fn connect_installed(dir: &Path) -> Result<Host, String> {
    connect_host(dir, false, &|| Ok(()))
}

fn connect_host(
    dir: &Path,
    allow_registered: bool,
    current: &dyn Fn() -> Result<(), String>,
) -> Result<Host, String> {
    let mut deadline = None;
    let mut pause = || -> Result<(), String> {
        let deadline = *deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(15));
        if Instant::now() >= deadline {
            return Err("EaClip 未及时就绪，请确认本机接口可用，或检查启动授权。".into());
        }
        std::thread::sleep(Duration::from_millis(150));
        Ok(())
    };
    let peer = wait_for_listener(
        allow_registered,
        current,
        |allow| listener(dir, allow),
        running,
        || package::verify_installed(dir).map(drop),
        || launch(dir),
        &mut pause,
    )?;
    // 一旦找到监听方，后续只等该实例的窗口就绪。身份或登记发生变化立即失败。
    let host = Host::new(dir, peer);
    while !health::when_free(current, || host.health(), &mut pause)? {
        pause()?;
    }
    Ok(host)
}

fn wait_for_listener(
    mut allow_registered: bool,
    current: &dyn Fn() -> Result<(), String>,
    mut lookup: impl FnMut(bool) -> Result<Option<Peer>, String>,
    mut is_running: impl FnMut() -> Result<bool, String>,
    verify: impl FnOnce() -> Result<(), String>,
    start: impl FnOnce() -> Result<(), String>,
    mut pause: impl FnMut() -> Result<(), String>,
) -> Result<Peer, String> {
    current()?;
    if let Some(peer) = lookup(allow_registered)? {
        return Ok(peer);
    }
    if !is_running()? {
        current()?;
        verify()?;
        // 校验安装清单可能耗时。窗口已经切走时，不能再启动宿主。
        current()?;
        if let Some(peer) = lookup(allow_registered)? {
            return Ok(peer);
        }
        if !is_running()? {
            current()?;
            start()?;
            allow_registered = false;
        }
    }
    // 外部宿主可能先出现进程、后开放端口。只有自行启动或验收安装时才限定发行版。
    loop {
        current()?;
        pause()?;
        current()?;
        if let Some(peer) = lookup(allow_registered)? {
            return Ok(peer);
        }
    }
}

fn running() -> Result<bool, String> {
    omnitrigger_windows::running_process_names().map(|names| {
        names.iter().any(|name| {
            name.eq_ignore_ascii_case(EXE) || name.eq_ignore_ascii_case("cliphost-gpui.exe")
        })
    })
}

/// 仅用户明确选择更新时请求正常退出。不能确认进程退出就保留旧安装。
fn stop_for_update(dir: &Path) -> Result<bool, String> {
    let Some(peer) = owner(dir)? else {
        return if running()? {
            Err("请等 EaClip 就绪或从托盘退出后再更新。".into())
        } else {
            Ok(false)
        };
    };
    let host = Host::new(dir, peer);
    if !host.ready()? {
        return Err("请等待 EaClip 就绪后再更新。".into());
    }
    host.send(
        "clip/chrome",
        json!({"kind":"mainHostCommand","command":"exit"}),
    )?;
    let deadline = Instant::now() + Duration::from_secs(12);
    while running()? {
        if Instant::now() >= deadline {
            return Err("未确认 EaClip 退出，已保留原安装。".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvocationSource {
    Action,
    QuickSearch,
    PanelButton,
    /// 仅供扩展页和动作库直接打开普通文件菜单，不从快捷键或试运行推断。
    WorkspaceButton,
}

impl From<crate::HitSource> for InvocationSource {
    fn from(source: crate::HitSource) -> Self {
        // 面板普通卡片沿用绑定权限。只有固定按钮会单独提交 PanelButton。
        match source {
            crate::HitSource::Search => Self::QuickSearch,
            _ => Self::Action,
        }
    }
}

impl InvocationSource {
    fn check_target(
        self,
        verb: Verb,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        // 剪贴板会使用原窗口作为粘贴目标，但不需要抓取选区。
        if !verb.needs_target() && !verb.is_clipboard() && self != Self::PanelButton {
            return Ok(());
        }
        check().map_err(|error| {
            if self == Self::PanelButton {
                crate::panel_direct::TARGET_CHANGED.to_owned()
            } else if verb.is_window_entry() {
                crate::selection_actions::MENU_TARGET_CHANGED.to_owned()
            } else {
                error
            }
        })
    }
}

pub(crate) fn invoke(
    verb: Verb,
    target: ScriptTarget,
    source: InvocationSource,
) -> Result<(), String> {
    if source == InvocationSource::WorkspaceButton && verb != Verb::FileMenu {
        return Err("此入口只能打开普通文件菜单。".into());
    }
    if verb == Verb::CollectCopy {
        return collect_copy::run(target);
    }
    if verb == Verb::FileMenu {
        return file_menu::run(target, source);
    }
    if verb.reviews_favorite() {
        return Err("请先在 Reflex 核对收藏内容。".into());
    }
    // 菜单只使用经过核对的原窗口，不取选区或网页，也不读取剪贴板。
    let capture = matches!(verb, Verb::CollectSelection | Verb::CollectPage);
    let check_target = || source.check_target(verb, || target.ensure_foreground());
    check_target()?;
    if capture && target.snapshot()?.process_id == std::process::id() {
        return Err("请在目标应用中用组合或轮盘触发此动作。".into());
    }
    let dir = root()?;
    let host = connect_checked(&dir, &check_target)?;
    running_host::require_draft_protection(&host, verb)?;
    let snapshot = target.snapshot()?;
    verb.check_origin(snapshot.process_id, host.peer.pid)?;
    let hwnd = verb.request_handle(snapshot.window_handle, snapshot.process_id, host.peer.pid);
    let request = if capture {
        if hwnd == 0 {
            return Err("请在目标应用中使用此动作。".into());
        }
        check_target()?;
        let text = if verb == Verb::CollectSelection {
            crate::selection_actions::read_text(
                &target,
                &omnitrigger_actions::CancellationToken::new(),
            )?
        } else {
            let (title, url) = crate::script_browser::foreground_page(
                &target,
                crate::script_browser::PageUse::Collection,
            )?;
            format!("{title}\r\n{url}")
        };
        verb.request(hwnd, Some(&text))?
    } else {
        verb.request(hwnd, None)?
    };
    // 抓取选区或网页可能耗时。开发实例还须复核其登记和当前数据目录。
    if capture && host.peer.registration.is_some() {
        host.check_owner()?;
        if !host.ready_checked(&check_target)? {
            return Err("EaClip 窗口尚未就绪，未发送命令。".into());
        }
    }
    host.send_checked("host/verb", request, check_target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_queries_never_mix_read_only_text_and_copy_or_affect_panel_aliases() {
        for (name, verb) in [
            (" 选中收藏 ", Verb::CollectSelection),
            ("只读文字收藏", Verb::CollectSelection),
            ("XzSc", Verb::CollectSelection),
            ("复制选区收藏", Verb::CollectCopy),
            (" FZSC ", Verb::CollectCopy),
            ("收藏选中文件", Verb::SaveSelectedFiles),
            (" WjSc ", Verb::SaveSelectedFiles),
            ("手动收藏网址", Verb::SaveTypedLink),
            (" SdScWz ", Verb::SaveTypedLink),
        ] {
            assert_eq!(Verb::collection_query(name), Some(verb));
            assert_eq!(Verb::panel_query(name), None);
            assert!(Verb::is_local_shortcut(
                &crate::plugins::PluginActionRef::eaclip(verb)
            ));
        }
        for name in [
            "选中",
            "复制选中收藏",
            "xzsc x",
            "只读文字",
            "fzsc1",
            "网页收藏",
            "sdscwz x",
        ] {
            assert_eq!(Verb::collection_query(name), None);
        }
    }

    #[test]
    fn saved_action_names_require_exact_references_without_expanding_wheel_candidates() {
        use crate::plugins::PluginActionRef;

        for verb in HISTORY_VERBS.into_iter().chain(WHEEL_VERBS) {
            let reference = PluginActionRef::eaclip(verb);
            assert_eq!(Verb::from_reference(&reference), Some(verb));
            assert_eq!(
                Verb::from_wheel_action(&reference),
                WHEEL_VERBS.contains(&verb).then_some(verb)
            );
            let mut changed = reference.clone();
            changed.action_version += 1;
            assert_eq!(Verb::from_reference(&changed), None);
            let mut other = reference;
            other.plugin_id = "other".into();
            assert_eq!(Verb::from_reference(&other), None);
        }
    }

    #[test]
    fn favorite_reviews_do_not_send_window_commands_or_create_text_drafts() {
        for verb in [
            Verb::SaveSelectedLink,
            Verb::SavePageLink,
            Verb::SaveSelectedFiles,
            Verb::SaveTypedLink,
        ] {
            assert!(verb.reviews_favorite());
            assert_eq!(verb.needs_target(), verb != Verb::SaveTypedLink);
            assert_eq!(verb.needs_page_connector(), verb == Verb::SavePageLink);
            assert!(!verb.opens_draft());
            assert!(verb.request(9, None).is_err());
            assert!(verb.request(9, Some("https://example.org")).is_err());
        }
    }

    #[test]
    fn exact_program_accepts_windows_separators_but_not_another_install() {
        let expected = Path::new("C:/Programs/ClipHostRust/cliphost-app.exe");
        assert!(same_program(
            Path::new(r"c:\Programs\ClipHostRust\ClipHost-app.exe"),
            expected
        ));
        assert!(!same_program(
            Path::new(r"c:\Other\ClipHostRust\cliphost-app.exe"),
            expected
        ));
    }
    #[test]
    fn health_requires_matching_release_listener_and_window_state() {
        use health::{validate as validate_health, State};
        let mut msg = json!({"ok":true,"service":"intellitools-cliphost-tauri","apiPort":PORT,"processId":42,"isDebugConfiguration":false,"processElevated":true,"windowRuntimeReady":true});
        assert_eq!(validate_health(&msg, 42, false).unwrap(), State::Ready);
        assert!(validate_health(&msg, 43, false).is_err());
        assert!(validate_health(&msg, 42, true).is_err());
        msg["isDebugConfiguration"] = true.into();
        assert_eq!(validate_health(&msg, 42, true).unwrap(), State::Ready);
        assert!(validate_health(&msg, 42, false).is_err());
        msg["windowRuntimeReady"] = false.into();
        assert_eq!(validate_health(&msg, 42, true).unwrap(), State::Starting);
        msg["service"] = "other".into();
        assert!(validate_health(&msg, 42, true).is_err());
    }
    #[test]
    fn category_menus_require_a_stable_target_and_never_send_text_or_choose_a_fallback() {
        let app = std::process::id();
        let host = app.wrapping_add(1);
        for (verb, query, alias) in [
            (Verb::ClipboardMenu, "剪贴板菜单", " JtBcD "),
            (Verb::WindowMenu, "窗口菜单", " CKcd "),
            (Verb::TextMenu, "文本菜单", " WbCd "),
        ] {
            assert!(verb.needs_target());
            assert!(!verb.needs_page_connector());
            assert!(!verb.is_clipboard());
            assert!(!verb.reviews_favorite());
            assert_eq!(Verb::menu_query(alias), Some(verb));
            assert_eq!(Verb::menu_query(query), Some(verb));
            assert_eq!(Verb::panel_query(query), None);
            assert!(Verb::is_local_shortcut(
                &crate::plugins::PluginActionRef::eaclip(verb)
            ));
            assert_eq!(verb.request_handle(42, app, host), 42);
            assert!(verb.check_origin(host, host).is_err());
            assert!(verb.request(0, None).is_err());
            assert!(verb.request(42, Some("other")).is_err());
            for source in [InvocationSource::Action, InvocationSource::QuickSearch] {
                assert_eq!(
                    source
                        .check_target(verb, || Err("原窗口不再可用".into()))
                        .unwrap_err(),
                    crate::selection_actions::MENU_TARGET_CHANGED
                );
            }
        }
        for query in [
            "剪贴板",
            "文件菜单",
            "jtb",
            "jtbcd x",
            "窗口",
            "ckcd2",
            "文本",
            "wbcd 2",
        ] {
            assert_eq!(Verb::menu_query(query), None);
        }
        for verb in [Verb::ClipToggle, Verb::ClipShow] {
            assert_eq!(verb.request_handle(42, app, host), 42);
            assert_eq!(verb.request_handle(42, host, host), 0);
        }
        assert_eq!(Verb::NewNote.request_handle(42, app, host), 0);
    }

    #[test]
    fn search_clipboard_only_opens_the_history_source_for_the_verified_receiver() {
        let verb = Verb::SearchClipboard;
        assert!(verb.needs_target() && verb.is_window_entry());
        assert!(!verb.is_clipboard() && !verb.is_category_menu() && !verb.needs_page_connector());
        assert!(Verb::is_local_shortcut(
            &crate::plugins::PluginActionRef::eaclip(verb)
        ));
        for term in [
            "搜索剪贴板",
            "剪贴板搜索",
            "搜索剪贴板历史",
            " SsjTB ",
            "JtBsS",
        ] {
            assert_eq!(Verb::panel_query(term), Some(verb));
        }
        for term in ["搜索剪贴", "ssjtb x", "jtbss1", "剪贴板:搜索"] {
            assert_eq!(Verb::panel_query(term), None);
        }
        assert!(verb.check_origin(7, 7).is_err());
        assert!(verb.check_origin(42, 7).is_ok());
        assert_eq!(
            verb.request_handle(64, std::process::id(), std::process::id().wrapping_add(1)),
            64
        );
        assert!(verb.request(0, None).is_err());
        assert!(verb.request(7, Some("other")).is_err());
        assert_eq!(
            verb.request(12, None).unwrap(),
            json!({"line":"search clip","context":{"targetWindowHandle":12,"isAutomaticRun":false,"triggerType":0}})
        );
        for source in [
            InvocationSource::Action,
            InvocationSource::QuickSearch,
            InvocationSource::PanelButton,
        ] {
            assert!(source.check_target(verb, || Err("changed".into())).is_err());
        }
    }

    #[test]
    fn sends_only_known_verbs_and_original_handle() {
        assert_eq!(
            Verb::ClipToggle.request(77, None).unwrap(),
            json!({"line":"clip toggle --tab clip","context":{"targetWindowHandle":77,"isAutomaticRun":false,"triggerType":0}})
        );
        assert_eq!(
            Verb::SearchToggle.request(88, None).unwrap()["line"],
            "search show_or_hide"
        );
        for (verb, line) in [
            (Verb::FileMenu, "menu file"),
            (Verb::ClipboardMenu, "menu clipboard"),
            (Verb::WindowMenu, "menu window"),
            (Verb::TextMenu, "menu text"),
            (Verb::SearchClipboard, "search clip"),
            (Verb::ClipShow, "clip show --tab clip"),
            (Verb::Bookmarks, "menu bookmarks"),
            (Verb::Reopen, "menu reopen"),
            (Verb::ReopenList, "menu reopen --show true"),
            (Verb::CollectCopy, "collect clip"),
        ] {
            let request = verb.request(77, None).unwrap();
            assert_eq!(request["line"], line);
            assert_eq!(request["context"]["targetWindowHandle"], 77);
            assert!(verb.request(77, Some("不应被拼接")).is_err());
        }
    }

    #[test]
    fn invoking_note_navigation_inside_the_host_cannot_replace_an_editor() {
        for verb in [Verb::NewNote, Verb::OpenFavorites] {
            assert!(verb.check_origin(5, 5).is_err());
            assert!(verb.check_origin(6, 5).is_ok());
        }
        assert!(Verb::SearchFavorites.check_origin(5, 5).is_ok());
    }

    #[test]
    fn note_actions_do_not_request_selected_text_files_or_page_data() {
        for (verb, line) in [
            (Verb::NewNote, "collect text"),
            (Verb::SearchFavorites, "search favor"),
            (Verb::OpenFavorites, "favor show --focus-search"),
        ] {
            assert!(!verb.needs_target());
            assert_eq!(verb.opens_draft(), verb == Verb::NewNote);
            assert_eq!(verb.request(0, None).unwrap()["line"], line);
            assert!(verb.request(42, Some("不应附加任何内容")).is_err());
        }
    }

    #[test]
    fn file_menu_preserves_the_complete_original_selection_or_rejects_it() {
        assert_eq!(file_menu_request(12, vec![]).unwrap()["line"], "menu file");
        assert!(file_menu_request(0, vec![]).is_err());
        let paths = vec![r"C:\A B\测试.txt".into(), r"D:\".into()];
        let request = file_menu_request(12, paths).unwrap();
        assert_eq!(request["context"]["targetWindowHandle"], 12);
        assert_eq!(
            request["line"],
            "menu file --files \"C:\\A B\\测试.txt;D:\\\\\""
        );
        for bad in [r"D:\a;b", r"D:\a ", "relative", "--show", "C:\\a\0b"] {
            let err = file_menu_request(12, vec![r"C:\safe".into(), bad.into()]).unwrap_err();
            assert!(!err.contains(bad));
        }
        assert!(file_menu_request(12, (0..33).map(|n| format!(r"D:\{n}")).collect()).is_err());
    }

    #[test]
    fn collection_requires_an_original_target_and_the_complete_text() {
        for verb in [Verb::CollectSelection, Verb::CollectPage] {
            assert!(verb.request(0, Some("测试")).is_err());
            assert!(verb.request(7, None).is_err());
            for bad in ["", " \t", "a\0b", &"🦀".repeat(4097)] {
                assert!(verb.request(7, Some(bad)).is_err());
            }
            assert!(verb.request(7, Some(&"🦀".repeat(4096))).is_ok());
        }
    }

    #[test]
    fn draft_text_remains_one_argument_including_quotes_and_trailing_slashes() {
        for text in [
            "--title 不是选项",
            "标题\r\nhttps://example.test/a?q=abc&b=2",
            "中文 🦀 \t",
            "a\" --data \"b",
            "a\\\\\"b\\",
            "末尾\\\\",
        ] {
            let request = Verb::CollectSelection.request(7, Some(text)).unwrap();
            let line = request["line"].as_str().unwrap();
            assert!(line.starts_with("collect text --data \""));
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::{LocalFree, HLOCAL};
            use windows::Win32::UI::Shell::CommandLineToArgvW;
            let input: Vec<_> = line.encode_utf16().chain([0]).collect();
            let mut count = 0;
            // 系统解析器返回同一块内存上的参数数组和文本，复制后一次释放。
            let args = unsafe {
                let ptr = CommandLineToArgvW(PCWSTR(input.as_ptr()), &mut count);
                assert!(!ptr.is_null());
                let args = std::slice::from_raw_parts(ptr, count as usize)
                    .iter()
                    .map(|s| s.to_string().unwrap())
                    .collect::<Vec<_>>();
                let _ = LocalFree(Some(HLOCAL(ptr.cast())));
                args
            };
            assert_eq!(args, ["collect", "text", "--data", text]);
            assert_eq!(request["context"]["targetWindowHandle"], 7);
        }
        assert_eq!(
            draft_line("a\" --data \"b").unwrap(),
            "collect text --data \"a\\\" --data \\\"b\""
        );
        assert_eq!(
            draft_line("末尾\\").unwrap(),
            "collect text --data \"末尾\\\\\""
        );
    }

    #[test]
    fn receipt_requires_acceptance_and_never_follows_redirects() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let accepted = r#"{"ok":true}"#;
        for (verb, expected, status, body, ok) in [
            (
                Verb::ClipToggle,
                "clip toggle --tab clip",
                200,
                accepted,
                true,
            ),
            (Verb::NewNote, "collect text", 200, accepted, true),
            (Verb::ClipboardMenu, "menu clipboard", 200, accepted, true),
            (Verb::WindowMenu, "menu window", 200, accepted, true),
            (Verb::TextMenu, "menu text", 200, accepted, true),
            (Verb::SearchClipboard, "search clip", 200, accepted, true),
            (Verb::ClipShow, "clip show --tab clip", 200, accepted, true),
            (Verb::ClipShow, "clip show --tab clip", 307, "{}", false),
            (Verb::SearchFavorites, "search favor", 200, accepted, true),
            (
                Verb::ReopenList,
                "menu reopen --show true",
                200,
                accepted,
                true,
            ),
            (
                Verb::OpenFavorites,
                "favor show --focus-search",
                200,
                accepted,
                true,
            ),
            (Verb::NewNote, "collect text", 200, r#"{"ok":false}"#, false),
            (Verb::NewNote, "collect text", 400, "{}", false),
            (Verb::ClipToggle, "clip toggle --tab clip", 200, "{}", false),
            (Verb::FileMenu, "menu file", 503, "{}", false),
            (Verb::ClipToggle, "clip toggle --tab clip", 403, "{}", false),
            (Verb::NewNote, "collect text", 307, "{}", false),
        ] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let url = format!("http://{}/api/host/verb", listener.local_addr().unwrap());
            let pending = url.clone();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buf = [0; 2048];
                while !request.ends_with(b"}") {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0 && request.len() < 8192);
                    request.extend_from_slice(&buf[..n]);
                }
                let text = std::str::from_utf8(&request).unwrap();
                assert!(text.starts_with("POST /api/host/verb "));
                let sent: Value =
                    serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap();
                assert_eq!(
                    sent,
                    json!({
                        "line": expected,
                        "context": {"targetWindowHandle":56, "isAutomaticRun":false, "triggerType":0}
                    })
                );
                write!(stream,"HTTP/1.1 {status} Test\r\nLocation: {pending}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
                drop(stream);
                listener
            });
            let response = client()
                .post(url)
                .send_json(verb.request(56, None).unwrap());
            assert_eq!(receipt(response).is_ok(), ok);
            let listener = server.join().unwrap();
            listener.set_nonblocking(true).unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }

    #[test]
    #[ignore = "只读探测正在运行的 EaClip，不启动程序或发送动作"]
    fn real_local_health() {
        check_running().unwrap();
    }
}
