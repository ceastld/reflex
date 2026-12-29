//! 日常轮盘的本机偏好只影响执行。保留原轮盘，按场景解析后的来源键替换，永不重排。
use super::*;
use crate::{
    legacy_wheel::{direct_quicker_call, legacy_id},
    reflex_home::routes::wheel_local_actions,
    settings::Binding,
    wheel_scenes::TargetContext,
};
use omnitrigger_core::{ExcludedApplications, WindowRole};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;
mod ui;

const BLOCKED: &str = "轮盘已停用 Quicker，此格没有可确认的直连动作。";
const SETTINGS: &str = "无法核对轮盘设置，已阻止 Quicker 调用。请在扩展页刷新。";
const CHANGED: &str = "轮盘或直连设置已变化，请重新呼出。";
const UNKNOWN: &str = "未识别原窗口，不能使用这个旧格的直连动作。";

#[derive(Clone)]
pub(super) struct Projection {
    /// 原来源只用于复核和定位，绝不能作为动作回退。
    sources: HashMap<u64, (WheelSlotKey, WheelSlot)>,
    reason: &'static str,
}

impl Projection {
    pub(super) fn blocked(&self, slot: &WheelSlot) -> Option<&'static str> {
        direct_quicker_call(&slot.action).then_some(self.reason)
    }
}

fn source<'a>(wheel: &'a WheelDefinition, key: &WheelSlotKey) -> Option<&'a WheelSlot> {
    if wheel.id != key.wheel_id {
        return None;
    }
    let slots = match key.application.as_deref() {
        None => &wheel.slots,
        Some(process) => &wheel.override_for_process(Some(process))?.slots,
    };
    slots.get(key.source_index)
}

impl ActiveWheel {
    pub(super) fn local_source(&self, id: u64) -> Option<&(WheelSlotKey, WheelSlot)> {
        self.local.as_ref()?.sources.get(&id)
    }

    fn project_local(
        &mut self,
        saved: &WheelDefinition,
        ids: &HashMap<WheelSlotKey, u64>,
        replacements: HashMap<WheelSlotKey, WheelSlot>,
        reason: &'static str,
    ) {
        let mut sources = HashMap::new();
        // runtime_ids 与可见格一一对应。场景覆盖格有不同的来源键，即使动作同名同位也不能借用。
        let visible: HashMap<_, _> = self
            .runtime_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        for (key, replacement) in replacements {
            let Some(&id) = ids.get(&key) else {
                continue;
            };
            let Some(&index) = visible.get(&id) else {
                continue;
            };
            let Some(original) = source(saved, &key) else {
                continue;
            };
            let Some(current) = self.definition.slots.get_mut(index) else {
                continue;
            };
            if original != current
                || original.scene.is_some()
                || original.position != replacement.position
                || key.application != self.application
                || legacy_id(&original.action).is_none()
            {
                continue;
            }
            sources.insert(id, (key, original.clone()));
            *current = replacement;
        }
        self.local = Some(Projection { sources, reason });
    }
}

impl Workspace {
    pub(crate) fn wheel_quicker_disabled(&self) -> bool {
        !self.test_data
            && self.plugin_settings_error.is_none()
            && self.plugins.wheel_quicker_disabled()
    }

    pub(super) fn apply_local_wheel(
        &self,
        active: &mut ActiveWheel,
        saved: &WheelDefinition,
        process: Option<&str>,
        context: TargetContext<'_>,
    ) {
        if self.test_data
            || active.is_trial()
            || (self.plugin_settings_error.is_none() && !self.plugins.wheel_quicker_disabled())
            || !active
                .definition
                .slots
                .iter()
                .any(|s| direct_quicker_call(&s.action))
        {
            return;
        }
        let (replacements, reason) = if self.plugin_settings_error.is_some() {
            (HashMap::new(), SETTINGS)
        } else if process.is_none()
            || context.process.is_none()
            || context.role == WindowRole::Unknown
        {
            (HashMap::new(), UNKNOWN)
        } else {
            (
                wheel_local_actions(
                    saved,
                    self.triggers.bindings(),
                    self.excluded_applications.saved(),
                ),
                BLOCKED,
            )
        };
        active.project_local(saved, &self.wheel_runtime_ids, replacements, reason);
    }

    /// 快拖可以在首帧之前结束。最终提交再次核对当前开关、运行编号与原始动作。
    pub(super) fn wheel_action_issue(
        &self,
        id: u64,
        entry: &WheelSlot,
        local_source: Option<&(WheelSlotKey, WheelSlot)>,
    ) -> Option<&'static str> {
        if !self.test_data && direct_quicker_call(&entry.action) {
            if self.plugin_settings_error.is_some() {
                return Some(SETTINGS);
            }
            if self.wheel_quicker_disabled() {
                return Some(BLOCKED);
            }
        }
        let (key, original) = local_source?;
        if !self.wheel_quicker_disabled()
            || self.wheel_runtime_ids.get(key) != Some(&id)
            || self.wheels_error.is_some()
        {
            return Some(CHANGED);
        }
        let Some(saved) = self.wheels.wheels.iter().find(|w| w.id == key.wheel_id) else {
            return Some(CHANGED);
        };
        if source(saved, key) != Some(original) {
            return Some(CHANGED);
        }
        // 编辑动作在定位时还会核对完整的原格与目标。
        if !matches!(entry.action, ActionSpec::EditWheel {})
            && wheel_local_actions(
                saved,
                self.triggers.bindings(),
                self.excluded_applications.saved(),
            )
            .get(key)
                != Some(entry)
        {
            return Some(CHANGED);
        }
        None
    }
}

/// 仅公开配置中的候选数量。未选布局、插件可用性和当前窗口仍会影响实际执行。
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    disabled: bool,
    replacements: BTreeMap<&'static str, usize>,
    blocked: usize,
    already_disabled: usize,
}

impl Summary {
    pub(crate) fn new(
        disabled: bool,
        wheels: &Wheels,
        bindings: &[Binding],
        excluded: &ExcludedApplications,
    ) -> Self {
        let mut summary = Self {
            disabled,
            ..Self::default()
        };
        for wheel in &wheels.wheels {
            let replacements = wheel_local_actions(wheel, bindings, excluded);
            for (process, slots) in std::iter::once((None, &wheel.slots)).chain(
                wheel
                    .app_overrides
                    .iter()
                    .map(|app| (Some(app.process.as_str()), &app.slots)),
            ) {
                for (i, slot) in slots.iter().enumerate() {
                    if !direct_quicker_call(&slot.action) {
                        continue;
                    }
                    if matches!(&slot.action, ActionSpec::External(e) if e.disabled_reason.is_some())
                    {
                        summary.already_disabled += 1;
                        continue;
                    }
                    let key = WheelSlotKey::new(wheel, process, i);
                    if let Some(local) = replacements.get(&key) {
                        let name = match &local.action {
                            ActionSpec::Plugin(reference) => {
                                crate::eaclip::Verb::from_reference(reference)
                                    .map(|verb| verb.wheel_label())
                            }
                            ActionSpec::EditWheel {} => Some("编辑轮盘"),
                            _ => None,
                        };
                        if let Some(label) = name {
                            *summary.replacements.entry(label).or_default() += 1;
                            continue;
                        }
                    }
                    summary.blocked += 1;
                }
            }
        }
        summary
    }
}
