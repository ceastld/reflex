//! 触发时固定来源和动作短名。只保留主执行器的调用标识，不保存命令、选区或回执正文。
use crate::{
    direct_feedback::local_failure_hint,
    eaclip::Verb,
    execution::{ExecutionEvent, ExecutionOutcome},
    legacy_wheel, ActionSpec,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    EaClip,
    Launcher,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Receipt {
    #[default]
    None,
    Unsubmitted(Kind),
    Waiting(Kind, u64, u64),
    Reported(&'static str),
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    label: Option<&'static str>,
    action: Option<&'static str>,
    receipt: Receipt,
}

impl Route {
    pub(crate) fn for_action(action: &ActionSpec, test_data: bool) -> Self {
        if let ActionSpec::Plugin(reference) = action {
            return match Verb::from_reference(reference) {
                Some(verb) if !test_data => Self::panel(verb),
                Some(verb @ (Verb::ClipToggle | Verb::SearchToggle)) => Self::history(verb),
                _ => Self::default(),
            };
        }
        if matches!(action, ActionSpec::Command(c) if c.is_default_eaclip_search()) {
            return if test_data {
                Self::history(Verb::SearchToggle)
            } else {
                Self {
                    label: Some("旧命令"),
                    action: Some(Verb::SearchToggle.wheel_label()),
                    ..Self::default()
                }
            };
        }
        let clipboard = legacy_wheel::product_clip(action);
        if test_data && clipboard {
            return Self::history(Verb::ClipToggle);
        }
        let receipt = match action {
            ActionSpec::External(entry) if legacy_wheel::quicker_launcher(entry) => {
                Receipt::Unsubmitted(Kind::Launcher)
            }
            _ => Receipt::None,
        };
        Self {
            label: legacy_wheel::source_label(action),
            action: clipboard.then(|| Verb::ClipToggle.wheel_label()),
            receipt,
        }
    }

    fn history(verb: Verb) -> Self {
        Self {
            label: Some("本档历史"),
            action: Some(verb.wheel_label()),
            receipt: Receipt::None,
        }
    }

    pub(crate) fn panel(verb: Verb) -> Self {
        Self {
            label: Some("EaClip"),
            action: Some(verb.wheel_label()),
            // 核对窗口的回执还包含用户取消等结果，不能据此认定收藏已提交。
            receipt: if verb.reviews_favorite() {
                Receipt::None
            } else {
                Receipt::Unsubmitted(Kind::EaClip)
            },
        }
    }

    pub(crate) fn label(&self) -> Option<&'static str> {
        self.label
    }

    pub(crate) fn action_label(&self) -> Option<&'static str> {
        self.action
    }

    pub(crate) fn status(&self) -> Option<&'static str> {
        match self.receipt {
            Receipt::None => None,
            Receipt::Unsubmitted(_) => Some("未提交"),
            Receipt::Waiting(..) => Some("等待回执"),
            Receipt::Reported(status) => Some(status),
        }
    }

    pub(crate) fn submitted(&mut self, id: u64, invocation: u64) {
        if let Receipt::Unsubmitted(kind) = self.receipt {
            self.receipt = Receipt::Waiting(kind, id, invocation);
        }
    }

    /// 只由主执行器调用。启动器一旦启动便结束本条记录的跟踪，退出码不能代表外部动作结果。
    pub(crate) fn finish(&mut self, event: &ExecutionEvent) -> bool {
        use ExecutionOutcome::*;
        let Receipt::Waiting(kind, id, invocation) = self.receipt else {
            return false;
        };
        if (event.id, event.invocation_id) != (id, invocation) {
            return false;
        }
        let status = match (kind, &event.outcome) {
            (Kind::EaClip, HostReply(Ok(_))) => "已接收",
            (Kind::EaClip, HostReply(Err(error)))
                if local_failure_hint(error).is_some()
                    || error == crate::eaclip::collect_copy::HOST_VERSION =>
            {
                "未提交"
            }
            (Kind::EaClip, HostReply(Err(_))) | (_, Unknown { .. }) => "未确认",
            (Kind::Launcher, Started { .. } | Launched { .. }) => "启动器已启动",
            (Kind::Launcher, Finished { .. }) => "启动器已退出",
            // 主执行器的 Failed 表示没有建成宿主调用线程，或没有成功启动进程。
            (_, Failed { .. }) => "未提交",
            _ => return false,
        };
        self.receipt = Receipt::Reported(status);
        true
    }
}
