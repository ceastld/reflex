//! 快拖和点击在收起轮盘后共用原格的运行编号。显示序号不能用作布局中的原始下标。
use super::*;
use crate::selection_actions::SelectionAction;

#[cfg(test)]
mod tests;

struct Destination {
    wheel_id: String,
    scope: Option<WheelScope>,
    cell: (u8, u8),
}

#[derive(Clone, Copy)]
struct LocalEdit<'a> {
    original: &'a (WheelSlotKey, WheelSlot),
    bindings: &'a [crate::settings::Binding],
    excluded: &'a omnitrigger_core::ExcludedApplications,
}

fn destination(
    wheels: &Wheels,
    scenes: &CompiledScenes,
    ids: &HashMap<WheelSlotKey, u64>,
    id: u64,
    name: &str,
    entry: &WheelSlot,
    local: Option<LocalEdit<'_>>,
) -> Option<Destination> {
    let mut keys = ids
        .iter()
        .filter_map(|(key, &value)| (value == id).then_some(key));
    let key = keys.next()?;
    if keys.next().is_some()
        || entry.scene.is_some()
        || !matches!(entry.action, ActionSpec::EditWheel {})
    {
        return None;
    }
    let wheel = wheels
        .wheels
        .iter()
        .find(|w| w.id == key.wheel_id && w.name == name)?;
    let slots = match key.application.as_deref() {
        None => &wheel.slots,
        Some(process) => &wheel.override_for_process(Some(process))?.slots,
    };
    let source = slots.get(key.source_index)?;
    if source.position != entry.position {
        return None;
    }
    if let Some(local) = local {
        // 展示时可临时改名。原格和当前投影都须逐项一致，禁止从场景格进入。
        let (original_key, original) = local.original;
        if key != original_key || source != original || source.scene.is_some() {
            return None;
        }
        let actions =
            crate::reflex_home::routes::wheel_local_actions(wheel, local.bindings, local.excluded);
        if actions.get(key) != Some(entry) {
            return None;
        }
    } else {
        if source.action != entry.action || source.label != entry.label {
            return None;
        }
        // resolve_for_target 清空了展示格的场景名，所属场景只能从原始槽位取得。
        if let Some(scene) = &source.scene {
            scene_scope(scenes, scene).ok()?;
        }
    }
    let (scope, cell) = wheel_slot_view_location(wheel, key, &source.label, scenes)?;
    Some(Destination {
        wheel_id: wheel.id.clone(),
        scope,
        cell,
    })
}

impl Workspace {
    pub(crate) fn has_wheel_draft(&self, cx: &gpui::App) -> bool {
        self.reviewing_home_wheel() || self.has_wheel_editor_draft(cx)
    }

    // 首页核对页提交自身批次时，仍要保护轮盘页的编辑内容。
    pub(crate) fn has_wheel_editor_draft(&self, cx: &gpui::App) -> bool {
        if self.home.trial.is_some()
            || self.wheel_replacements.is_some()
            || self.wheel_layout_copy.is_some()
            || self.chrome_picker.is_some()
            || self.wheel_history_change.is_some()
            || self.wheel_reset_pending.is_some()
            || self.wheel_moving
            || self.wheel_replacing
            || !self.wheel_copy_target.read(cx).text_ref().is_empty()
        {
            return true;
        }
        let Some(index) = self.selected_wheel_index() else {
            return self.wheel_selected.is_some();
        };
        let wheel = &self.wheels.wheels[index];
        if self.wheel_name.read(cx).text_ref() != wheel.name
            || self.wheel_scope_for(wheel) != self.wheel_scope
        {
            return true;
        }
        let Some((ring, sector)) = self.wheel_cell else {
            return false;
        };
        if !self.wheel_slot_shortcut.read(cx).text_ref().is_empty() {
            return true;
        }
        let view = scope_view(wheel, self.wheel_scope.as_ref(), &self.wheel_scenes);
        let slot = slot_at(&view, ring, sector);
        if slot != self.wheel_slot_selected {
            return true;
        }
        let label = self.wheel_slot_label.read(cx).text_ref();
        let Some(index) = slot else {
            return !label.is_empty();
        };
        let slot = &view.slots[index];
        if label != slot.label {
            return true;
        }
        match &slot.action {
            ActionSpec::Local(action) => {
                self.wheel_local_editor.snapshot(cx).as_ref() != Ok(action)
            }
            ActionSpec::Selection(
                SelectionAction::SearchOrOpenFile { url }
                | SelectionAction::SearchPrefixOrOpenFile { url },
            ) => self.wheel_search_url.read(cx).text_ref() != url.as_str(),
            _ => false,
        }
    }

    fn locate_invoking_layout(
        &mut self,
        id: u64,
        name: &str,
        entry: &WheelSlot,
        local_source: Option<&(WheelSlotKey, WheelSlot)>,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if self.recording
            || self.mode.history_only()
            || self.legacy_close_requested
            || self.wheels_error.is_some()
        {
            return Err("当前无法编辑轮盘。");
        }
        if local_source.is_some() && !self.wheel_quicker_disabled() {
            return Err("轮盘设置已变化，请重新呼出。");
        }
        let target = destination(
            &self.wheels,
            &self.wheel_scenes,
            &self.wheel_runtime_ids,
            id,
            name,
            entry,
            local_source.map(|original| LocalEdit {
                original,
                bindings: self.triggers.bindings(),
                excluded: self.excluded_applications.saved(),
            }),
        )
        .ok_or("原轮盘格已变化，请重新呼出。")?;
        if self.has_wheel_draft(cx) {
            return Err("已保留当前编辑，请先完成或取消后再打开轮盘布局。");
        }
        // 先完成所有核对。常规切格会自动保存旧名称，此处仅加载目标，不写配置。
        self.open_page(Page::Wheels, cx);
        self.select_wheel(target.wheel_id, cx);
        self.wheel_scope = target.scope;
        self.wheel_cell = Some(target.cell);
        self.load_wheel_cell(cx);
        self.smooth_scroll.reset("wheel-editor-content");
        Ok(())
    }

    pub(super) fn edit_invoking_layout(
        &mut self,
        id: u64,
        name: &str,
        entry: &WheelSlot,
        local_source: Option<&(WheelSlotKey, WheelSlot)>,
        cx: &mut Context<Self>,
    ) {
        let result = self.locate_invoking_layout(id, name, entry, local_source, cx);
        let _ = self
            .main_window
            .update(cx, |_, window, _| crate::reveal_workspace_window(window));
        match result {
            Ok(()) => self.record_hit(
                Vec::new(),
                format!("{name} · {}", entry.label),
                HitSource::Wheel,
            ),
            Err(reason) => self.show_toast(Vec::new(), reason.into(), HitSource::Wheel, cx),
        }
        cx.notify();
    }
}
