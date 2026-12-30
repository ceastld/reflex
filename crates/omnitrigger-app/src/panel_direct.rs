//! 触发面板请求的提交核对。顶部固定入口独立于用户绑定、筛选结果和数字键序号。
use crate::{
    eaclip::{self, Verb},
    execution::{ExecutionEvent, ExecutionOutcome},
    plugins::PluginActionRef,
    settings::{ActionSpec, Binding},
    trigger_panel::{DirectButtons, PanelDirect, PanelTarget},
    Context, HitSource, Workspace,
};

pub(crate) const TARGET_CHANGED: &str = "面板原窗口已变化，未提交。";
const BUSY: &str = "EaClip 正在处理上次操作，请稍后再试。";
const REVIEW_BUSY: &str = "请先完成或取消上一次收藏核对。";
const CONNECTOR: &str = "请先在扩展页安装浏览器连接器。";
const UNAVAILABLE: &str = "请检查日常 EaClip 是否已启用。";
const REJECTED: &str = "未提交，请检查原窗口和 EaClip。";

impl PanelDirect {
    pub(crate) fn verb(self) -> Verb {
        match self {
            Self::FileMenu => Verb::FileMenu,
            Self::Clipboard => Verb::ClipToggle,
            Self::ClipShow => Verb::ClipShow,
            Self::ClipboardMenu => Verb::ClipboardMenu,
            Self::WindowMenu => Verb::WindowMenu,
            Self::TextMenu => Verb::TextMenu,
            Self::SearchClipboard => Verb::SearchClipboard,
            Self::Tool(tool) => tool.verb(),
        }
    }
}

// 异步队列可能跨过下一次呼出，只消费当前面板的一次点击。
// 提交前面板已同步收起；过期请求不能再把新面板收起。
pub(super) fn claim(current: &mut u64, generation: u64) -> bool {
    if *current != generation {
        return false;
    }
    *current = current.wrapping_add(1);
    true
}

pub(super) fn binding_matches(
    current: Option<&Binding>,
    requested: &Binding,
    target: &PanelTarget,
) -> bool {
    requested.enabled
        && !matches!(requested.action, ActionSpec::ShowPanel)
        && current == Some(requested)
        && target.matches(&requested.spec)
}

impl Workspace {
    fn panel_verb_ready(&self, verb: Verb) -> bool {
        self.eaclip_verb(&PluginActionRef::eaclip(verb)) == Ok(verb)
    }

    fn panel_direct_ready(&self) -> bool {
        !self.test_data
            && !self.mode.history_only()
            && !self.recording
            && !self.legacy_close_requested
            && [
                Verb::FileMenu,
                Verb::ClipToggle,
                Verb::ClipShow,
                Verb::ClipboardMenu,
                Verb::WindowMenu,
                Verb::TextMenu,
                Verb::SearchClipboard,
            ]
            .into_iter()
            .all(|verb| self.panel_verb_ready(verb))
    }

    fn panel_review_busy(&self) -> bool {
        self.link_review.is_some() || self.executor.is_group_running(eaclip::LINK_GROUP)
    }

    pub(crate) fn panel_direct_buttons(&self, target: &PanelTarget) -> Option<DirectButtons> {
        if target.original.is_none() || !self.panel_direct_ready() {
            return None;
        }
        Some(DirectButtons {
            generation: self.panel_show_generation,
            busy: self.executor.is_group_running(eaclip::GROUP),
            review_busy: self.panel_review_busy(),
            connector: self.panel_verb_ready(Verb::SavePageLink),
        })
    }

    pub(crate) fn run_panel_direct(
        &mut self,
        action: PanelDirect,
        target: PanelTarget,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if !claim(&mut self.panel_show_generation, generation) {
            return;
        }
        let result = self.submit_panel_direct(action, &target);
        if let Err(reason) = result {
            self.show_toast(
                Vec::new(),
                format!("{} · {reason}", action.label()),
                HitSource::Panel,
                cx,
            );
        }
    }

    fn submit_panel_direct(
        &mut self,
        action: PanelDirect,
        target: &PanelTarget,
    ) -> Result<(), &'static str> {
        let verb = action.verb();
        if !self.panel_direct_ready() {
            return Err(UNAVAILABLE);
        }
        if !self.panel_verb_ready(verb) {
            return Err(
                if verb.needs_page_connector() && !self.browser_connector_ui.installed() {
                    CONNECTOR
                } else {
                    UNAVAILABLE
                },
            );
        }
        if verb.reviews_favorite() {
            if self.panel_review_busy() {
                return Err(REVIEW_BUSY);
            }
        } else if self.executor.is_group_running(eaclip::GROUP) {
            return Err(BUSY);
        }
        let original = target.original.ok_or(TARGET_CHANGED)?;
        target.check_window().map_err(|_| TARGET_CHANGED)?;
        original.ensure_foreground().map_err(|_| TARGET_CHANGED)?;
        if let PanelDirect::Tool(tool) = action {
            if let Some(issue) = tool.target_issue(&target.foreground) {
                return Err(issue);
            }
        }
        let id = self.triggers.allocate_id().map_err(|_| REJECTED)?;
        let (invocation, review) = self
            .executor
            .submit_panel_direct(id, action, original)
            .map_err(|_| REJECTED)?;
        if let Some(session) = review {
            // 核对与普通窗口命令可以并行，取消、保存和失败由 finish_link_review 区分。
            self.link_review = Some((invocation, HitSource::Panel, session));
        }
        self.direct_feedback.panel_accepted(id, invocation, action);
        let mut route = crate::hit_route::Route::panel(verb);
        route.submitted(id, invocation);
        self.record_action_hit(
            Vec::new(),
            format!("EaClip · {}", action.label()),
            HitSource::Panel,
            route,
            None,
        );
        Ok(())
    }

    /// 只消费匹配的面板回执。临时调用不进入绑定详情，也不把宿主原文带回面板。
    pub(crate) fn finish_panel_direct(
        &mut self,
        event: &ExecutionEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(reply) = self.direct_feedback.panel_reply(event) else {
            return false;
        };
        match reply {
            Ok(label) => self.record_action_status(event.id, format!("EaClip 已接收{label}请求。")),
            Err(notice) => {
                if let ExecutionOutcome::HostReply(Err(error)) = &event.outcome {
                    self.refresh_after_host_error(error);
                }
                self.direct_notice(notice, cx);
                self.record_action_status(event.id, "面板操作未确认完成，未重复提交。".into());
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trigger_panel::PanelTool;

    impl Workspace {
        pub(crate) fn check_panel_direct_status(&mut self) {
            // 临时工作区模拟日常插件，不能用测试档的历史代替连接。
            let before = self.hits.len();
            assert!(self.panel_direct_ready());
            let context = self.panel_context(PanelTarget::default());
            assert_eq!(context.generation, self.panel_show_generation);
            assert!(context.direct_queries);
            assert!(self.panel_direct_buttons(&PanelTarget::default()).is_none());
            for action in [
                PanelDirect::Clipboard,
                PanelDirect::FileMenu,
                PanelDirect::ClipShow,
                PanelDirect::ClipboardMenu,
                PanelDirect::WindowMenu,
                PanelDirect::TextMenu,
                PanelDirect::SearchClipboard,
            ]
            .into_iter()
            .chain(PanelTool::ALL.map(PanelDirect::Tool))
            {
                assert_eq!(
                    self.submit_panel_direct(action, &PanelTarget::default()),
                    Err(if action.verb() == Verb::SavePageLink {
                        CONNECTOR
                    } else {
                        TARGET_CHANGED
                    })
                );
                self.test_data = true;
                assert!(!self.panel_context(PanelTarget::default()).direct_queries);
                assert_eq!(
                    self.submit_panel_direct(action, &PanelTarget::default()),
                    Err(UNAVAILABLE)
                );
                self.test_data = false;
            }
            self.eaclip_changing = true;
            assert!(!self.panel_direct_ready());
            assert!(self.panel_context(PanelTarget::default()).direct_queries);
            self.eaclip_changing = false;
            assert_eq!(self.hits.len(), before);
            assert!(!self.executor.is_group_running(eaclip::GROUP));
            assert!(!self.panel_review_busy());
        }
    }

    #[test]
    fn same_id_does_not_authorize_a_changed_or_disabled_binding() {
        let mut original = crate::settings::defaults().remove(0);
        original.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
        let target = PanelTarget::default();
        let accepts = |current| binding_matches(current, &original, &target);
        assert!(accepts(Some(&original)));
        assert!(!accepts(None));
        let mut changed = original.clone();
        changed.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
        assert!(!accepts(Some(&changed)));
        let mut changed = original.clone();
        let ActionSpec::Plugin(reference) = &mut changed.action else {
            panic!()
        };
        reference.parameters.insert("extra".into(), true.into());
        assert!(!accepts(Some(&changed)));
        let mut changed = original.clone();
        changed.message.push('!');
        assert!(!accepts(Some(&changed)));
        let mut changed = original.clone();
        changed.enabled = false;
        assert!(!accepts(Some(&changed)));
        assert!(!binding_matches(Some(&changed), &changed, &target));
    }

    #[test]
    fn ordinary_requests_recheck_both_sampled_scopes_before_dispatch() {
        let mut binding = crate::settings::defaults().remove(0);
        binding.spec.process_scope.allow = vec!["editor".into()];
        binding.spec.pointer_scope.allow = vec!["reader".into()];
        let mut target = PanelTarget::default();
        target.foreground.process = Some("editor.exe".into());
        assert!(!binding_matches(Some(&binding), &binding, &target));
        target.pointer.process = Some("Reader.EXE".into());
        assert!(binding_matches(Some(&binding), &binding, &target));
        let mut changed = binding.clone();
        changed.spec.process_scope.allow.clear();
        assert!(!binding_matches(Some(&changed), &binding, &target));
        target.foreground.process = Some("other.exe".into());
        assert!(!binding_matches(Some(&binding), &binding, &target));
    }

    #[test]
    fn panel_clicks_select_only_the_fixed_window_actions() {
        for (action, verb, command) in [
            (PanelDirect::FileMenu, Verb::FileMenu, "file-menu"),
            (PanelDirect::Clipboard, Verb::ClipToggle, "clip-toggle"),
            (PanelDirect::ClipShow, Verb::ClipShow, "clip-show"),
            (
                PanelDirect::ClipboardMenu,
                Verb::ClipboardMenu,
                "clipboard-menu",
            ),
            (PanelDirect::WindowMenu, Verb::WindowMenu, "window-menu"),
            (PanelDirect::TextMenu, Verb::TextMenu, "text-menu"),
            (
                PanelDirect::SearchClipboard,
                Verb::SearchClipboard,
                "search-clipboard",
            ),
        ] {
            assert_eq!(action.verb(), verb);
            assert_eq!(action.verb().id(), command);
            let reference = PluginActionRef::eaclip(verb);
            assert_eq!(Verb::from_reference(&reference), Some(verb));
            assert!(reference.parameters.is_empty());
        }
    }

    #[test]
    fn tool_reviews_never_replace_a_window_receipt_or_report_cancellation_as_success() {
        let mut pending = crate::direct_feedback::Pending::default();
        pending.panel_accepted(1, 2, PanelDirect::Clipboard);
        for tool in [PanelTool::SavePageLink, PanelTool::SaveSelectedFiles] {
            let action = PanelDirect::Tool(tool);
            assert!(action.verb().reviews_favorite());
            pending.panel_accepted(3, 4, action);
            let mut route = crate::hit_route::Route::panel(action.verb());
            route.submitted(3, 4);
            let cancelled = ExecutionEvent {
                id: 3,
                invocation_id: 4,
                outcome: ExecutionOutcome::HostReply(Ok("已取消收藏。")),
            };
            assert!(pending.panel_reply(&cancelled).is_none());
            assert!(!route.finish(&cancelled));
            assert_eq!(route.status(), None);
        }
        let accepted = ExecutionEvent {
            id: 1,
            invocation_id: 2,
            outcome: ExecutionOutcome::HostReply(Ok("仅确认已接收")),
        };
        assert!(matches!(
            pending.panel_reply(&accepted),
            Some(Ok("剪贴板历史"))
        ));
    }

    #[test]
    fn tool_window_commands_use_the_panel_target_change_notice_once() {
        for (tool, verb) in [
            (PanelTool::SearchToggle, Verb::SearchToggle),
            (PanelTool::Bookmarks, Verb::Bookmarks),
            (PanelTool::ReopenList, Verb::ReopenList),
            (PanelTool::OpenFavorites, Verb::OpenFavorites),
            (PanelTool::SearchFavorites, Verb::SearchFavorites),
            (PanelTool::NewNote, Verb::NewNote),
            (PanelTool::CollectSelection, Verb::CollectSelection),
        ] {
            let action = PanelDirect::Tool(tool);
            assert_eq!(action.verb(), verb);
            assert!(!verb.reviews_favorite());
            let mut pending = crate::direct_feedback::Pending::default();
            pending.panel_accepted(1, 2, action);
            let failure = ExecutionEvent {
                id: 1,
                invocation_id: 2,
                outcome: ExecutionOutcome::HostReply(Err(TARGET_CHANGED.into())),
            };
            let notice = pending.panel_reply(&failure).unwrap().unwrap_err();
            assert!(notice.hint.contains("前台已变化"));
            assert!(pending.panel_reply(&failure).is_none());
        }
    }

    #[test]
    fn stale_or_duplicate_clicks_cannot_consume_another_opening() {
        let mut current = 7;
        assert!(!claim(&mut current, 6));
        assert!(claim(&mut current, 7));
        assert!(!claim(&mut current, 7));
        assert_eq!(current, 8);
        current = u64::MAX;
        assert!(claim(&mut current, u64::MAX));
        assert!(!claim(&mut current, u64::MAX));
        assert_eq!(current, 0);
    }
}
