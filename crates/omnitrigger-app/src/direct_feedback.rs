//! 直接触发后才显示短提示。回执按提交时的身份匹配，不能从当前轮盘或最近命中反推。
use crate::{
    browser_actions::{BrowserCommand, BrowserEvent, BrowserOutcome},
    eaclip::{self, Verb},
    execution::{ExecutionEvent, ExecutionOutcome, SubmitError},
    plugins::PluginActionRef,
    ActionSpec, Context, HitSource, Workspace,
};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

pub(crate) struct Notice {
    source: HitSource,
    label: &'static str,
    pub(crate) hint: &'static str,
}

impl Workspace {
    pub(crate) fn direct_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        // 不重复记命中，不显示外部消息、参数或选区内容。
        self.show_toast(
            Vec::new(),
            format!("{} · {}", notice.label, notice.hint),
            notice.source,
            cx,
        );
    }

    pub(crate) fn refresh_after_host_error(&mut self, error: &str) {
        // 重新下发触发器会取消正在进行的长按和拖拽。仅本地核对失败时不重置监听。
        if local_failure_hint(error).is_none() {
            self.plugins.refresh_availability();
            self.sync_bindings();
        }
    }
}

fn direct(source: HitSource) -> bool {
    matches!(source, HitSource::Input | HitSource::Wheel)
}

fn host_notice(verb: Verb, source: HitSource) -> bool {
    direct(source)
        || (source == HitSource::Panel && (verb == Verb::FileMenu || verb.is_window_entry()))
}

pub(crate) enum Issue {
    Busy,
    Changed,
    Unavailable,
}

impl Issue {
    pub(crate) fn notice(self, action: &ActionSpec, source: HitSource) -> Option<Notice> {
        let (label, unavailable) = match action {
            ActionSpec::Plugin(reference) => {
                let verb = Verb::from_reference(reference)?;
                if !host_notice(verb, source) {
                    return None;
                }
                (verb.wheel_label(), "请在扩展页检查 EaClip。")
            }
            _ if !direct(source) => return None,
            ActionSpec::Browser(browser) if browser.command.needs_target() => {
                (browser.command.label(), "请在扩展页检查浏览器连接器。")
            }
            ActionSpec::Selection(selection) => (selection.label(), "请检查选区动作设置。"),
            _ => return None,
        };
        let hint = match self {
            Self::Busy => "上次操作还没结束，本次未执行。",
            Self::Changed => "无法确认原窗口，本次未执行。",
            Self::Unavailable => unavailable,
        };
        Some(Notice {
            source,
            label,
            hint,
        })
    }
}

pub(crate) fn host_busy(
    error: &SubmitError,
    reference: &PluginActionRef,
    source: HitSource,
) -> Option<Notice> {
    if !matches!(error, SubmitError::Busy(_)) {
        return None;
    }
    Issue::Busy.notice(&ActionSpec::Plugin(reference.clone()), source)
}

pub(crate) fn host_rejection(reference: &PluginActionRef, source: HitSource) -> Option<Notice> {
    let verb = Verb::from_reference(reference)?;
    host_notice(verb, source).then(|| Notice {
        source,
        label: verb.wheel_label(),
        hint: "未提交，请检查原窗口和 EaClip 状态。",
    })
}

// 普通面板卡片仍需更新绑定状态。只有顶部独立按钮的回执可提前消费。
#[derive(Clone, Copy)]
enum HostRoute {
    Action(HitSource),
    PanelButton,
    Search,
}

struct HostCall {
    id: u64,
    invocation: u64,
    verb: Verb,
    route: HostRoute,
}

pub(crate) struct BrowserCall {
    label: &'static str,
    source: HitSource,
}

impl BrowserCall {
    pub(crate) fn new(command: &BrowserCommand, source: HitSource) -> Option<Self> {
        (direct(source) && command.needs_target()).then(|| Self {
            label: command.label(),
            source,
        })
    }

    fn notice(self, hint: &'static str) -> Notice {
        Notice {
            source: self.source,
            label: self.label,
            hint,
        }
    }

    pub(crate) fn rejected(self) -> Notice {
        self.notice("未提交，请保持 Chrome 在前台并等待上次操作结束。")
    }
}

#[derive(Default)]
pub(crate) struct Pending {
    // EaClip 务必使用同一并发组，旧终态被取走后执行器才允许下一次接纳。
    host: Option<HostCall>,
    // 浏览器执行器独立保留 ID 至终态。只在成功接纳后写入，拒绝的重复请求不覆盖来源。
    browser: HashMap<u64, BrowserCall>,
}

impl Pending {
    pub(crate) fn host_accepted(
        &mut self,
        id: u64,
        invocation: u64,
        verb: Verb,
        source: HitSource,
    ) {
        // 链接和文件收藏共用独立核对窗口，不可覆盖普通窗口命令。
        if verb.reviews_favorite() {
            return;
        }
        let route = if host_notice(verb, source) {
            HostRoute::Action(source)
        } else if source == HitSource::Search {
            HostRoute::Search
        } else {
            return;
        };
        self.host = Some(HostCall {
            id,
            invocation,
            verb,
            route,
        });
    }

    pub(crate) fn host_reply(&mut self, event: &ExecutionEvent) -> Option<Notice> {
        let HostRoute::Action(source) = self.host.as_ref()?.route else {
            return None;
        };
        self.finish_host(event, source)?.err()
    }

    /// 快搜已有独立提示，只交还与本次执行完全匹配的结果。
    pub(crate) fn search_reply(
        &mut self,
        event: &ExecutionEvent,
    ) -> Option<Result<&'static str, Notice>> {
        if !matches!(self.host.as_ref()?.route, HostRoute::Search) {
            return None;
        }
        self.finish_host(event, HitSource::Search)
    }

    pub(crate) fn panel_accepted(
        &mut self,
        id: u64,
        invocation: u64,
        action: crate::trigger_panel::PanelDirect,
    ) {
        let verb = action.verb();
        if verb.reviews_favorite() {
            return;
        }
        self.host = Some(HostCall {
            id,
            invocation,
            verb,
            route: HostRoute::PanelButton,
        });
    }

    pub(crate) fn panel_reply(
        &mut self,
        event: &ExecutionEvent,
    ) -> Option<Result<&'static str, Notice>> {
        if !matches!(self.host.as_ref()?.route, HostRoute::PanelButton) {
            return None;
        }
        self.finish_host(event, HitSource::Panel)
    }

    fn take_host(&mut self, event: &ExecutionEvent) -> Option<HostCall> {
        let call = self.host.as_ref()?;
        if (call.id, call.invocation) != (event.id, event.invocation_id)
            || !matches!(
                event.outcome,
                ExecutionOutcome::HostReply(_) | ExecutionOutcome::Failed { .. }
            )
        {
            return None;
        }
        self.host.take()
    }

    fn finish_host(
        &mut self,
        event: &ExecutionEvent,
        source: HitSource,
    ) -> Option<Result<&'static str, Notice>> {
        let call = self.take_host(event)?;
        let hint = match &event.outcome {
            ExecutionOutcome::HostReply(Ok(_)) => None,
            ExecutionOutcome::HostReply(Err(error)) => Some(host_hint(call.verb, error)),
            ExecutionOutcome::Failed { .. } => Some("未能启动 EaClip 调用，本次未执行。"),
            _ => return None,
        };
        let label = call.verb.wheel_label();
        Some(match hint {
            None => Ok(label),
            Some(hint) => Err(Notice {
                source,
                label,
                hint,
            }),
        })
    }

    pub(crate) fn browser_accepted(&mut self, id: u64, call: BrowserCall) {
        self.browser.insert(id, call);
    }

    pub(crate) fn browser_reply(&mut self, event: &BrowserEvent) -> Option<Notice> {
        let hint = match &event.outcome {
            BrowserOutcome::Started => return None,
            BrowserOutcome::Succeeded { .. } => None,
            BrowserOutcome::Failed {
                code, effect_state, ..
            } => Some(browser_hint(code, effect_state.as_deref())),
        };
        let call = self.browser.remove(&event.id)?;
        Some(call.notice(hint?))
    }
}

// 只显示固定文案。尤其不能把连接器的原始消息、任意返回码或系统路径放进浮层。
fn browser_hint(code: &str, effect: Option<&str>) -> &'static str {
    match (code, effect) {
        ("focus_unconfirmed", Some("partial")) => "已打开标签页，请切换到无痕窗口查看。",
        (_, Some("partial")) => "操作只完成了一部分，请先检查结果。",
        ("clipboard_failed", _) => "剪贴板写入结果未确认，请先检查。",
        ("open_unconfirmed", _) => "打开结果未确认，请先检查 Chrome。",
        (_, Some("not_started")) => match code {
            "target_changed" | "ordinary_window_required" => "请保持原 Chrome 普通窗口在前台。",
            "clipboard_unavailable" => "无法打开剪贴板，请检查占用。",
            "permission_required" => "请允许 Chrome 扩展读取标签页。",
            "unsupported_url" => "只支持普通 HTTP 或 HTTPS 网页。",
            "page_unavailable" | "ambiguous_profile" | "ambiguous_window" => {
                "请只连接一个 Chrome 配置并保持网页在前台。"
            }
            "timeout" => "浏览器超时，未发送打开请求。",
            _ => "请检查 Chrome 扩展和浏览器连接器。",
        },
        _ => "结果未确认，请先检查，未重复提交。",
    }
}

// 只认提交前的固定本地错误。未知消息和宿主失败仍走可用性复核。
pub(crate) fn local_failure_hint(error: &str) -> Option<&'static str> {
    use crate::selection_actions::{
        DESKTOP_UNCONFIRMED, FILES_REQUIRED, FOLDER_AMBIGUOUS, FOLDER_UNCONFIRMED,
        MENU_TARGET_CHANGED, MENU_TIMEOUT, SELECTION_CHANGED, TOO_MANY_FILES,
    };
    use eaclip::collect_copy;
    Some(match error {
        crate::panel_direct::TARGET_CHANGED => "前台已变化，未提交。请回到原窗口重新呼出。",
        collect_copy::UNSAFE => collect_copy::UNSAFE,
        collect_copy::FOCUS => collect_copy::FOCUS,
        collect_copy::BUSY => collect_copy::BUSY,
        collect_copy::EMPTY => collect_copy::EMPTY,
        eaclip::MENU_WRONG_WINDOW => eaclip::MENU_WRONG_WINDOW,
        eaclip::HOST_BUSY => eaclip::HOST_BUSY,
        eaclip::CLIP_SHOW_VERSION => eaclip::CLIP_SHOW_VERSION,
        eaclip::NEW_NOTE_VERSION => eaclip::NEW_NOTE_VERSION,
        eaclip::PATH_DELIMITER => "路径含分号或末尾空白，未提交。",
        FILES_REQUIRED => FILES_REQUIRED,
        DESKTOP_UNCONFIRMED => DESKTOP_UNCONFIRMED,
        FOLDER_UNCONFIRMED => FOLDER_UNCONFIRMED,
        FOLDER_AMBIGUOUS => FOLDER_AMBIGUOUS,
        SELECTION_CHANGED => SELECTION_CHANGED,
        MENU_TIMEOUT => MENU_TIMEOUT,
        MENU_TARGET_CHANGED => MENU_TARGET_CHANGED,
        eaclip::PATHS_INVALID | TOO_MANY_FILES => "请减少选中的文件或缩短路径。",
        eaclip::EDIT_PENDING => "请先在 EaClip 中完成编辑。",
        _ => return None,
    })
}

fn host_hint(verb: Verb, error: &str) -> &'static str {
    if let Some(hint) = local_failure_hint(error) {
        return hint;
    }
    match error {
        eaclip::collect_copy::HOST_VERSION => eaclip::collect_copy::HOST_VERSION,
        eaclip::UNCONFIRMED | eaclip::INCOMPATIBLE if verb == Verb::CollectCopy => {
            "复制结果未知，请检查剪贴板和 EaClip 提示，未重复提交。"
        }
        eaclip::UNCONFIRMED => "EaClip 未确认结果，未重复提交。",
        eaclip::ACCESS_DENIED => "请检查 EaClip 的本机访问权限。",
        eaclip::INCOMPATIBLE => "请检查 EaClip 版本是否支持这个动作。",
        _ if verb.is_category_menu() => "未能打开菜单，请检查原窗口和 EaClip。",
        _ if verb == Verb::SearchClipboard => "未能搜索剪贴板，请检查原窗口和 EaClip。",
        _ if verb.needs_target() => "未能执行，请检查原窗口、选区和 EaClip。",
        _ => "未能执行，请检查 EaClip 是否就绪。",
    }
}
