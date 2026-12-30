//! 文件载入或保存期间快搜失焦也会保留。再次呼出要核对原窗口，不能沿用旧动作回调。
use super::{
    search_hwnd, Context, EaClipShortcuts, QuickSearch, ScriptTarget, ShortcutTarget, Window,
    Workspace,
};
use omnitrigger_windows::ScriptTargetSnapshot;
use std::{cell::Cell, rc::Rc};

/// 还原前台可能同步销毁快搜，已排队的请求不能依赖窗口仍在来核验。
#[derive(Clone, Default)]
pub(super) struct Ticket(Rc<Cell<bool>>);

impl Ticket {
    pub(super) fn current(&self) -> bool {
        !self.0.get()
    }

    fn renew(&mut self) {
        self.0.set(true);
        *self = Self::default();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Reuse {
    Keep,
    Replace,
    Clear,
}

fn reuse(
    previous: Option<ScriptTargetSnapshot>,
    requested: Option<ScriptTargetSnapshot>,
    search: Option<isize>,
) -> Reuse {
    let (Some(next), Some(search)) = (requested, search) else {
        return Reuse::Clear;
    };
    if next.window_handle == search as usize {
        // 在快搜自身再次按下呼出组合，不把搜索框当成粘贴目标。
        if previous.is_some() {
            Reuse::Keep
        } else {
            Reuse::Clear
        }
    } else if previous == Some(next) {
        Reuse::Keep
    } else {
        Reuse::Replace
    }
}

impl QuickSearch {
    pub(crate) fn close_on_toggle(&self, window: &mut Window) -> bool {
        // 失焦时为文件操作保留的窗口应重新呼出，使用这次触发的目标。
        if self.file_operation_in_progress() && !window.is_window_active() {
            return false;
        }
        window.remove_window();
        true
    }

    pub(super) fn renew_origin(
        &mut self,
        target: Option<ShortcutTarget>,
        workspace: &Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = target
            .and_then(|target| ScriptTarget::capture(target).ok())
            .filter(|target| target.ensure_foreground().is_ok());
        let previous = self.action_target.and_then(|target| target.snapshot().ok());
        let requested = next.and_then(|target| target.snapshot().ok());
        // 同一窗口再次呼出时，期间也可能改过快捷键。
        self.index.eaclip_keys.reset();
        self.action_target = match reuse(previous, requested, search_hwnd(window)) {
            Reuse::Keep => {
                cx.notify();
                return;
            }
            Reuse::Replace => next,
            Reuse::Clear => None,
        };
        self.origin_ticket.renew();
        self.record_notice = None;
        // 此时外层正更新 Workspace，直接用传入的只读引用。保留输入、文件操作和预览。
        let changed = self
            .index
            .eaclip_shortcuts
            .refresh(workspace, self.action_target.is_some());
        let input = self.input.read(cx);
        if EaClipShortcuts::direct_query(input.text_ref()).is_some()
            || matches!(
                super::scoped_query(input.text_ref()),
                Some((super::Scope::EaClip, _))
            )
        {
            if changed {
                let query = input.text();
                self.refresh_results(&query, window, cx);
            }
            // 不把上个窗口里手选的同名旧动作当成新窗口的默认项。
            self.selected = 0;
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_compares_window_and_process_identity_and_never_falls_back_on_failure() {
        let a = ScriptTargetSnapshot {
            window_handle: 11,
            process_id: 1,
            thread_id: 2,
            process_created_file_time: 3,
        };
        let search = Some(99);
        let own = ScriptTargetSnapshot {
            window_handle: 99,
            ..a
        };
        assert_eq!(reuse(Some(a), Some(a), search), Reuse::Keep);
        assert_eq!(reuse(Some(a), Some(own), search), Reuse::Keep);
        assert_eq!(reuse(None, Some(own), search), Reuse::Clear);
        assert_eq!(reuse(Some(a), None, search), Reuse::Clear);
        assert_eq!(reuse(Some(a), Some(a), None), Reuse::Clear);
        for other in [
            ScriptTargetSnapshot {
                window_handle: 12,
                ..a
            },
            ScriptTargetSnapshot { process_id: 4, ..a },
            ScriptTargetSnapshot { thread_id: 5, ..a },
            ScriptTargetSnapshot {
                process_created_file_time: 6,
                ..a
            },
        ] {
            assert_eq!(reuse(Some(a), Some(other), search), Reuse::Replace);
            assert_eq!(reuse(None, Some(other), search), Reuse::Replace);
        }
    }

    #[test]
    fn late_requests_expire_even_if_the_original_window_is_selected_again() {
        let mut ticket = Ticket::default();
        let first = ticket.clone();
        ticket.renew();
        let second = ticket.clone();
        ticket.renew();
        assert!(!first.current() && !second.current() && ticket.current());
    }
}
