//! 试用只投影到本次呼出的可见轮盘。键保留原布局及原下标，不按可见顺序猜测。
use super::*;
use crate::wheel_scenes::WheelSlotKey;
use std::collections::HashMap;

#[cfg(test)]
mod tests;

const CHANGED: &str = "轮盘或勾选的原格已变化，请重新核对。";
const NO_MATCH: &str = "当前布局没有已勾选的 EaClip 直连格，本次试用已取消。";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Trial {
    before: WheelDefinition,
    targets: HashMap<WheelSlotKey, WheelSlot>,
}

fn slots<'a>(wheel: &'a WheelDefinition, process: Option<&str>) -> Option<&'a [WheelSlot]> {
    match process {
        None => Some(&wheel.slots),
        Some(_) => Some(&wheel.override_for_process(process)?.slots),
    }
}

impl Trial {
    pub(in crate::reflex_home) fn new(
        change: &Change,
        picks: &Picks,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Result<Self, String> {
        // 原提案和当前选择分别复核。试用取后者，包括补选、笔记用途与免复制替代。
        if change.before.validate().is_err()
            || change.subset(&BTreeSet::new(), bindings, excluded)? != *change
        {
            return Err(CHANGED.into());
        }
        let selected = change.picked(picks, bindings, excluded)?;
        let mut targets = HashMap::new();
        for row in &selected.rows {
            let (_, target) = row.quick_replacement(&selected.before).ok_or(CHANGED)?;
            if target != row.route {
                return Err("试用不支持发送复制命令，请使用免复制预选。".into());
            }
            let Route::EaClip(verb) = target else {
                continue;
            };
            let process = row.process.as_deref();
            let index = slots(&selected.before, process)
                .and_then(|slots| {
                    slots.iter().position(|slot| {
                        slot.scene.is_none() && slot.position == Some(row.position)
                    })
                })
                .ok_or(CHANGED)?;
            let replacement = slots(&selected.after, process)
                .and_then(|slots| slots.get(index))
                .ok_or(CHANGED)?;
            let key = WheelSlotKey::new(&selected.before, process, index);
            if replacement.scene.is_some()
                || replacement.position != Some(row.position)
                || replacement.action != direct(verb)
                || targets.insert(key, replacement.clone()).is_some()
            {
                return Err(CHANGED.into());
            }
        }
        if targets.is_empty() {
            return Err("请至少勾选一个可试用的 EaClip 直连格。".into());
        }
        Ok(Self {
            before: selected.before,
            targets,
        })
    }

    pub(crate) fn wheel_id(&self) -> &str {
        &self.before.id
    }

    pub(crate) fn count(&self) -> usize {
        self.targets.len()
    }

    pub(crate) fn project(
        &self,
        saved: &WheelDefinition,
        resolved: &mut WheelDefinition,
        keys: &[WheelSlotKey],
    ) -> Result<Vec<bool>, String> {
        if saved != &self.before
            || resolved.id != saved.id
            || resolved.name != saved.name
            || resolved.accent != saved.accent
            || !resolved.app_overrides.is_empty()
            || resolved.slots.len() != keys.len()
            || keys
                .windows(2)
                .any(|pair| pair[0].source_index >= pair[1].source_index)
        {
            return Err(CHANGED.into());
        }
        let process = keys.first().ok_or(NO_MATCH)?.application.as_deref();
        let original = slots(saved, process).ok_or(CHANGED)?;
        let expected = self
            .targets
            .keys()
            .filter(|key| key.application.as_deref() == process)
            .count();
        if expected == 0 {
            return Err(NO_MATCH.into());
        }
        let mut positions = HashSet::new();
        let mut enabled = Vec::with_capacity(keys.len());
        for (slot, key) in resolved.slots.iter().zip(keys) {
            let source = original.get(key.source_index).ok_or(CHANGED)?;
            let position = slot.position.ok_or(CHANGED)?;
            // resolve_for_target 已去掉场景名。只允许与原始普通格相符的键进入白名单。
            if key.wheel_id != saved.id
                || key.application.as_deref() != process
                || slot.scene.is_some()
                || slot.position != source.position
                || slot.label != source.label
                || slot.action != source.action
                || !positions.insert((position.ring, position.sector))
            {
                return Err(CHANGED.into());
            }
            enabled.push(source.scene.is_none() && self.targets.contains_key(key));
        }
        // 普通格可能被同方位场景盖住，但方位不会消失。试用候选本身不允许有场景覆盖。
        if enabled.iter().filter(|&&on| on).count() != expected
            || original.iter().any(|slot| {
                slot.scene.is_none()
                    && slot
                        .position
                        .is_none_or(|p| !positions.contains(&(p.ring, p.sector)))
            })
        {
            return Err(CHANGED.into());
        }
        for (slot, key) in resolved.slots.iter_mut().zip(keys) {
            if let Some(target) = self.targets.get(key) {
                slot.clone_from(target);
            } else {
                slot.action = ActionSpec::Notification;
            }
        }
        Ok(enabled)
    }
}
