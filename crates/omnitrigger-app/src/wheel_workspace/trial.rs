//! 从已保存的布局解析可见格，再按原始槽位应用单次试用。与普通轮盘共用运行编号。
use super::*;
use crate::{eaclip::Verb, reflex_home::WheelTrial, wheel_scenes::TargetContext};
use omnitrigger_core::WindowRole;
use std::rc::Rc;

#[cfg(test)]
mod tests;

const CHANGED: &str = "试用范围或前台已变化，已取消本次试用。";
const DISABLED: &str = "此格不在本次试用范围内。";

#[derive(Clone)]
pub(super) struct TrialView {
    pub(super) ticket: Rc<WheelTrial>,
    pub(super) enabled: Vec<bool>,
    process: String,
    image: String,
    role: WindowRole,
}

impl TrialView {
    fn allows(&self, index: usize, entry: &WheelSlot) -> bool {
        self.enabled.get(index) == Some(&true)
            && matches!(&entry.action,ActionSpec::Plugin(reference)
                if Verb::from_reference(reference).is_some_and(|verb|verb!=Verb::CollectCopy))
    }

    fn still_matches(
        &self,
        view: &Workspace,
        active: &ActiveWheel,
        target: omnitrigger_windows::ShortcutTarget,
    ) -> bool {
        if !view.verify_wheel_trial(&self.ticket) {
            return false;
        }
        let (Ok(process), Ok((image, role))) = (
            omnitrigger_windows::shortcut_target_context(target),
            omnitrigger_windows::shortcut_target_scene_context(target),
        ) else {
            return false;
        };
        if process != self.process || image != self.image || role != self.role {
            return false;
        }
        let Some(saved) = view
            .wheels
            .wheels
            .iter()
            .find(|w| w.id == self.ticket.plan.wheel_id())
        else {
            return false;
        };
        let (mut definition, keys) = crate::wheel_scenes::resolve_for_target(
            saved,
            &view.wheel_scenes,
            Some(&process),
            TargetContext {
                process: Some(&image),
                role,
            },
        );
        self.ticket
            .plan
            .project(saved, &mut definition, &keys)
            .is_ok_and(|allowed| allowed == self.enabled)
            && definition == active.definition
            && keys.len() == active.runtime_ids.len()
            && keys
                .iter()
                .zip(&active.runtime_ids)
                .all(|(key, id)| view.wheel_runtime_ids.get(key) == Some(id))
            && omnitrigger_windows::capture_shortcut_target().ok() == Some(target)
    }
}

impl ActiveWheel {
    pub(crate) fn is_trial(&self) -> bool {
        self.trial.is_some()
    }

    pub(super) fn apply_trial(
        &mut self,
        ticket: Rc<WheelTrial>,
        saved: &WheelDefinition,
        scenes: &CompiledScenes,
        process: Option<&str>,
        context: TargetContext<'_>,
    ) -> Result<(), String> {
        let (Some(process), Some(image)) = (process, context.process) else {
            return Err(CHANGED.into());
        };
        if context.role == WindowRole::Unknown || self.is_trial() {
            return Err(CHANGED.into());
        }
        let (original, keys) =
            crate::wheel_scenes::resolve_for_target(saved, scenes, Some(process), context);
        if original != self.definition || self.runtime_ids.len() != keys.len() {
            return Err(CHANGED.into());
        }
        let enabled = ticket.plan.project(saved, &mut self.definition, &keys)?;
        self.trial = Some(TrialView {
            ticket,
            enabled,
            process: process.into(),
            image: image.into(),
            role: context.role,
        });
        Ok(())
    }

    pub(super) fn trial_blocked(&self, index: usize, slot: &WheelSlot) -> Option<&'static str> {
        self.trial
            .as_ref()
            .filter(|trial| !trial.allows(index, slot))
            .map(|_| DISABLED)
    }

    pub(super) fn click_selection(
        &self,
        view: &Workspace,
        target: Option<omnitrigger_windows::ShortcutTarget>,
        slot: usize,
        reopen_list: bool,
    ) -> Result<(u64, String, WheelSlot), &'static str> {
        let (id, name, entry) = self.selection(slot)?;
        if let Some(trial) = &self.trial {
            if reopen_list
                || view.drag_wheel_session.is_some()
                || view.wheel_registered.is_none()
                || !target.is_some_and(|t| trial.still_matches(view, self, t))
            {
                return Err(CHANGED);
            }
            return Ok((id, format!("试用 · {name}"), entry));
        }
        reopen::clicked(entry, reopen_list).map(|entry| (id, name, entry))
    }
}

impl Workspace {
    pub(crate) fn open_bound_wheel(
        &mut self,
        id: &str,
        target: Option<omnitrigger_windows::ShortcutTarget>,
        source: HitSource,
        cx: &mut Context<Self>,
    ) {
        self.open_wheel_placed(id, None, target, source == HitSource::Input, cx);
    }

    pub(super) fn open_wheel_placed(
        &mut self,
        id: &str,
        placement: Option<DragPlacement>,
        target: Option<omnitrigger_windows::ShortcutTarget>,
        input: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .active_wheel
            .as_ref()
            .is_some_and(|w| w.is_trial() && w.definition.id == id)
        {
            self.hide_wheel(cx);
            cx.notify();
            return;
        }
        let ticket = self
            .home
            .wheel_trial
            .as_ref()
            .filter(|t| t.plan.wheel_id() == id)
            .cloned();
        if let Some(t) = &ticket {
            if !input || target.is_none() {
                self.show_toast(
                    Vec::new(),
                    "请在目标应用用原呼出组合试用轮盘。".into(),
                    HitSource::Wheel,
                    cx,
                );
                return;
            }
            if !self.trial_is_current(t) {
                self.stop_wheel_trial(cx);
                self.show_toast(Vec::new(), CHANGED.into(), HitSource::Wheel, cx);
                return;
            }
        }
        let trying = ticket.is_some();
        self.present_wheel(id, placement, target, ticket, cx);
        if trying
            && !self
                .active_wheel
                .as_ref()
                .is_some_and(ActiveWheel::is_trial)
        {
            self.clear_wheel_trial();
            cx.notify();
        }
    }

    /// 只有用户在原应用再次点选或按键确认才能执行。松手早于首帧时也不派发。
    pub(super) fn release_trial_drag(
        &mut self,
        drag: &DragWheelSession,
        position: (i32, i32),
        cx: &mut Context<Self>,
    ) {
        let Some(trial) = &drag.wheel.trial else {
            return;
        };
        let selected = crate::radial_wheel::drag_target(
            drag.origin,
            position,
            &drag.wheel.definition,
            drag.cancel_radius_px,
            drag.scale,
        );
        let current = self
            .active_wheel
            .as_ref()
            .and_then(|w| w.trial.as_ref())
            .is_some_and(|active| Rc::ptr_eq(&active.ticket, &trial.ticket));
        if selected == crate::radial_wheel::DragTarget::Cancel
            || !current
            || !self.trial_is_current(&trial.ticket)
            || !self.wheel_window.is_some_and(|window| {
                window
                    .update(cx, |view, _, cx| {
                        view.update_drag(position, cx);
                        view.finish_trial_drag(cx);
                    })
                    .is_ok()
            })
        {
            self.hide_wheel(cx);
            self.status = "已取消直连试用。".into();
        } else {
            self.status = "直连试用 · 请点击试用格，或用方向键选择后按 Enter。".into();
        }
        cx.notify();
    }
}
