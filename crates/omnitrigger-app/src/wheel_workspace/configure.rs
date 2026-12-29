//! 顶部设置按钮对应整个可见布局。轮盘内的「编辑轮盘」格另可精确定位来源场景。
use super::*;

impl ActiveWheel {
    fn editor_layout(&self, wheels: &Wheels, id: &str) -> Option<Option<WheelScope>> {
        if self.definition.id != id {
            return None;
        }
        let wheel = wheels.wheels.iter().find(|w| w.id == id)?;
        match self.application.as_deref() {
            None => Some(None),
            Some(process) => {
                let app = wheel.override_for_process(Some(process))?;
                Some(Some(WheelScope::App(app.process.clone())))
            }
        }
    }
}

impl Workspace {
    pub(super) fn configure_visible_wheel(
        &mut self,
        id: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if self.wheel_generation != generation
            || self.wheel_active.as_deref() != Some(id)
            || self.drag_wheel_session.is_some()
            || self
                .active_wheel
                .as_ref()
                .is_some_and(ActiveWheel::is_trial)
        {
            return;
        }
        let layout = self
            .active_wheel
            .as_ref()
            .and_then(|active| active.editor_layout(&self.wheels, id));
        let valid = self.ready
            && !self.paused
            && !self.recording
            && !self.mode.history_only()
            && !self.legacy_close_requested
            && self.wheels_error.is_none()
            && self.wheel_target.is_some_and(|target| {
                omnitrigger_windows::capture_shortcut_target().ok() == Some(target)
            });
        self.hide_wheel(cx);
        let Some(scope) = layout.filter(|_| valid) else {
            self.status = "轮盘或原窗口已变化，请重新呼出。".into();
            return;
        };
        if self.has_wheel_draft(cx) {
            self.show_toast(
                Vec::new(),
                "已保留当前编辑，请先完成或取消后再打开轮盘布局。".into(),
                HitSource::Wheel,
                cx,
            );
        } else {
            self.open_page(Page::Wheels, cx);
            self.select_wheel(id.to_owned(), cx);
            self.wheel_scope = scope;
            self.load_wheel_cell(cx);
            self.smooth_scroll.reset("wheel-editor-content");
        }
        let _ = self
            .main_window
            .update(cx, |_, window, _| crate::reveal_workspace_window(window));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheel_scenes::TargetContext;
    use omnitrigger_core::WindowRole;
    #[test]
    fn gear_uses_the_resolved_layout_and_rejects_a_removed_override() {
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        wheel
            .copy_layout_to_application(None, "Chrome.EXE")
            .unwrap();
        let id = wheel.id.clone();
        let mut service =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        let mut ids = HashMap::new();
        let mut active = |process| {
            ActiveWheel::for_target(
                wheel,
                &CompiledScenes::default(),
                Some(process),
                TargetContext {
                    process: Some(process),
                    role: WindowRole::Application,
                },
                &mut ids,
                &mut service,
            )
            .unwrap()
        };
        let chrome = active("chrome.exe");
        let fallback = active("editor.exe");
        assert_eq!(
            chrome.editor_layout(&wheels, &id),
            Some(Some(WheelScope::App("Chrome.EXE".into())))
        );
        assert_eq!(fallback.editor_layout(&wheels, &id), Some(None));
        assert!(chrome.editor_layout(&wheels, "other").is_none());
        wheels.wheels[0].app_overrides.clear();
        assert!(chrome.editor_layout(&wheels, &id).is_none());
    }
}
