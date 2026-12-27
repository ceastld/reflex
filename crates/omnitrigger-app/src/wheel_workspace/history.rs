//! 旧程序和动作包可能指定另一份资料库。只有用户确认后才改为标准历史入口。
use super::{editor_slot_key, scope_view, slot_at, store_view, WheelScope};
use crate::{
    eaclip::{Verb, HISTORY_VERBS},
    plugins::PluginActionRef,
    scenes::CompiledScenes,
    wheels::{WheelDefinition, WheelSlot},
    ActionSpec, Context, Workspace,
};
use std::rc::Rc;

#[cfg(test)]
mod tests;

pub(crate) struct Change {
    wheel: WheelDefinition,
    pub(crate) scope: Option<WheelScope>,
    pub(crate) source: WheelSlot,
    pub(crate) verb: Verb,
    test_data: bool,
}

const CHANGED: &str = "格子或布局已变化，请重新选择要更换的动作。";

impl Change {
    pub(crate) fn inherited(&self) -> bool {
        matches!(&self.scope, Some(WheelScope::Scene(name)) if self.source.scene.as_ref() != Some(name))
    }

    pub(crate) fn action(&self) -> ActionSpec {
        ActionSpec::Plugin(PluginActionRef::eaclip(self.verb))
    }

    fn apply(
        &self,
        wheel: &mut WheelDefinition,
        scope: Option<&WheelScope>,
        cell: Option<(u8, u8)>,
        scenes: &CompiledScenes,
        test_data: bool,
    ) -> Result<(), String> {
        if *wheel != self.wheel || scope != self.scope.as_ref() || test_data != self.test_data {
            return Err(CHANGED.into());
        }
        let (ring, sector) = cell.ok_or(CHANGED)?;
        let mut view = scope_view(wheel, scope, scenes);
        let index = slot_at(&view, ring, sector).ok_or(CHANGED)?;
        if view.slots[index] != self.source {
            return Err(CHANGED.into());
        }
        if self.inherited() {
            // 沿用格只能在当前场景中覆盖，不改通用格或其他场景的来源。
            view.slots[index].action = self.action();
            return store_view(wheel, scope, view, scenes);
        }
        // 按原序号原位更新，保留均分布局及交错存放的场景格顺序。
        let key = editor_slot_key(wheel, scope, &self.source).ok_or(CHANGED)?;
        let slots = match scope {
            Some(WheelScope::App(process)) => {
                &mut wheel
                    .app_overrides
                    .iter_mut()
                    .find(|app| app.process == *process)
                    .ok_or(CHANGED)?
                    .slots
            }
            _ => &mut wheel.slots,
        };
        let slot = slots.get_mut(key.source_index).ok_or(CHANGED)?;
        if slot.action != self.source.action
            || slot.label != self.source.label
            || slot.scene != self.source.scene
        {
            return Err(CHANGED.into());
        }
        slot.action = self.action();
        Ok(())
    }
}

impl Workspace {
    pub(super) fn review_history_change(
        &mut self,
        action: &ActionSpec,
        (ring, sector): (u8, u8),
        cx: &mut Context<Self>,
    ) -> bool {
        if self.wheel_history_change.is_some() {
            return true;
        }
        let ActionSpec::Plugin(reference) = action else {
            return false;
        };
        let Some(verb) = Verb::from_reference(reference).filter(|v| HISTORY_VERBS.contains(v))
        else {
            return false;
        };
        let Some(index) = self.selected_wheel_index() else {
            return true;
        };
        let wheel = &self.wheels.wheels[index];
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_scope_for(wheel) != self.wheel_scope
        {
            return true;
        }
        let view = scope_view(wheel, self.wheel_scope.as_ref(), &self.wheel_scenes);
        let Some(index) = slot_at(&view, ring, sector) else {
            return self.wheel_replacing;
        };
        let source = &view.slots[index];
        if !self.wheel_replacing {
            return true;
        }
        if !matches!(
            source.action,
            ActionSpec::Invoke(_) | ActionSpec::Command(_)
        ) {
            return false;
        }
        self.wheel_history_change = Some(Rc::new(Change {
            wheel: wheel.clone(),
            scope: self.wheel_scope.clone(),
            source: source.clone(),
            verb,
            test_data: self.test_data,
        }));
        self.smooth_scroll.cancel("wheel-editor-content");
        self.smooth_scroll.reset("wheel-history-confirm");
        self.error = None;
        cx.notify();
        true
    }

    pub(crate) fn confirm_history_change(&mut self, change: &Rc<Change>, cx: &mut Context<Self>) {
        if self.recording
            || !self.wheel_replacing
            || !self
                .wheel_history_change
                .as_ref()
                .is_some_and(|active| Rc::ptr_eq(active, change))
        {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let mut proposed = self.wheels.clone();
        let wheel = &mut proposed.wheels[index];
        let scope = self.wheel_scope_for(wheel);
        if let Some(reason) = self.wheel_editor_unavailable(&change.action()) {
            self.error = Some(reason);
        } else if let Err(error) = change.apply(
            wheel,
            scope.as_ref(),
            self.wheel_cell,
            &self.wheel_scenes,
            self.test_data,
        ) {
            self.wheel_history_change = None;
            self.error = Some(error);
        } else if self.commit_wheels(proposed, cx) {
            self.wheel_replacing = false;
            self.load_wheel_cell(cx);
            self.smooth_scroll.reset("wheel-editor-content");
            self.status = format!(
                "“{}”已改用 EaClip · {}。",
                change.source.label,
                change.verb.wheel_label()
            );
        }
        cx.notify();
    }
}
