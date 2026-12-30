//! 先收完整的键鼠组合，再建一份独立的 EaClip 草稿。这里不提交动作，也不保存绑定。
use super::{PluginActionRef, Verb, Workspace};
use crate::{settings, Listener, RecordingIntent};
use gpui::{App, Context};
use omnitrigger_core::TriggerSpec;

#[cfg(test)]
mod tests;

impl Workspace {
    pub(crate) fn eaclip_review_block(&self) -> Option<String> {
        if self.home_changes_pending() {
            return Some("请先在首页处理正在编辑或等待核对的方案。".into());
        }
        // 外部助手可以在打开快搜后提交方案。在开始、完成和保存时只检查元数据。
        match settings::reflex::has_pending(&settings::path()) {
            Ok(false) => None,
            Ok(true) => Some("请先在首页确认或放弃待核对的方案。".into()),
            Err(_) => Some("无法核对待确认方案，请在首页检查配置。".into()),
        }
    }

    pub(crate) fn eaclip_record_block(&self, verb: Verb, cx: &App) -> Option<String> {
        self.record_block_for_listener(verb, self.listener(), cx)
    }

    fn record_block_for_listener(
        &self,
        verb: Verb,
        listener: Listener,
        cx: &App,
    ) -> Option<String> {
        if listener != Listener::Listening {
            return Some("请先恢复输入监听，再录制组合。".into());
        }
        self.eaclip_setup_block(verb, cx)
    }

    fn eaclip_setup_block(&self, verb: Verb, cx: &App) -> Option<String> {
        if self.test_data || !self.mode.owns_input_engine() {
            return Some("请在日常主窗口为 EaClip 设置组合。".into());
        }
        if self.recording {
            return Some("请先结束当前录制。".into());
        }
        if self.legacy_close_requested || self.quit_after_eaclip {
            return Some("工作区正在关闭，未创建快捷键。".into());
        }
        if self.eaclip_busy || self.eaclip_changing {
            return Some("EaClip 正在准备中，请稍后再试。".into());
        }
        match self.eaclip_verb(&PluginActionRef::eaclip(verb)) {
            Ok(found) if found == verb => {}
            Ok(_) => return Some("EaClip 动作已变化，请重新选择。".into()),
            Err(error) => return Some(error),
        }
        if self.binding_reload_notice.is_some() {
            return Some("配置已变化，请先在触发器页处理重新载入提示。".into());
        }
        if self.pending.is_some()
            || self.confirm_delete.is_some()
            || self.preset_edit_id.is_some()
            || self.package_picker_for_draft
            || self.scene_picker_open
            || self.selected.is_some_and(|id| {
                self.binding(id)
                    .is_none_or(|binding| self.has_binding_edits(binding, cx))
            })
        {
            return Some("请先在触发器页保存或取消正在编辑的操作。".into());
        }
        if self.link_review.is_some() {
            return Some("请先完成或取消正在核对的收藏。".into());
        }
        if self.has_wheel_draft(cx) {
            return Some("请先完成或取消轮盘编辑。".into());
        }
        self.eaclip_review_block()
    }

    pub(crate) fn eaclip_preset_block(&self, verb: Verb, keys: &str, cx: &App) -> Option<String> {
        if crate::eaclip::shortcuts::suggestion(verb, self.triggers.bindings()) != Some(keys) {
            return Some("组合或绑定已变化，请重新打开快搜。".into());
        }
        self.eaclip_setup_block(verb, cx)
    }

    /// 切回主窗口后再次核对。点击推荐组合只填草稿，不开始录制或直接保存。
    pub(crate) fn open_eaclip_preset(&mut self, verb: Verb, keys: &str, cx: &mut Context<Self>) {
        if let Some(reason) = self.eaclip_preset_block(verb, keys, cx) {
            self.error = Some(reason);
            cx.notify();
            return;
        }
        self.draft_eaclip_shortcut(verb, cx);
        if let Some(spec) = &self.pending {
            self.eaclip_recorded_draft = Some((spec.id, verb));
            self.status = format!("已填入 {keys}，核对后点击“添加触发器”。");
        }
    }

    pub(crate) fn record_eaclip_shortcut(&mut self, verb: Verb, cx: &mut Context<Self>) {
        if let Some(reason) = self.eaclip_record_block(verb, cx) {
            self.error = Some(reason);
            cx.notify();
            return;
        }
        self.begin_recording(RecordingIntent::EaClip(verb), cx);
    }

    pub(crate) fn finish_eaclip_recording(
        &mut self,
        verb: Verb,
        spec: TriggerSpec,
        cx: &mut Context<Self>,
    ) {
        self.open_recorded_eaclip_draft(verb, spec, self.listener(), cx);
    }

    fn open_recorded_eaclip_draft(
        &mut self,
        verb: Verb,
        mut spec: TriggerSpec,
        listener: Listener,
        cx: &mut Context<Self>,
    ) {
        // 录制期间可能切换插件、修改配置或收到新的核对请求。
        if let Some(reason) = self.record_block_for_listener(verb, listener, cx) {
            self.error = Some(reason);
            self.status = "未创建 EaClip 快捷键草稿。".into();
            return;
        }
        let Some(id) = self.draft_id(None) else {
            self.status = "未创建 EaClip 快捷键草稿。".into();
            return;
        };
        spec.id = id;
        spec.conditions.clear();
        spec.process_scope = Default::default();
        spec.pointer_scope = Default::default();
        self.scene_edit = None;
        self.scene_picker_open = false;
        let title = verb.wheel_label();
        self.open_plugin_draft(PluginActionRef::eaclip(verb), title, spec, cx);
        self.eaclip_recorded_draft = Some((id, verb));
        self.status = if self.conflict.is_some() {
            format!("EaClip「{title}」的组合有冲突，请重新录制。")
        } else {
            format!("已为 EaClip「{title}」录制组合，核对后点击“添加触发器”。")
        };
    }
}
