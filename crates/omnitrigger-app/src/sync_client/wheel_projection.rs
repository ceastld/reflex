//! 轮盘的账号投影。显式方位可以留空；旧布局由数组顺序确定方位，不能抽掉单个槽位。
use crate::{
    browser_actions::{BrowserAction, BrowserCommand},
    eaclip::{Verb, HISTORY_VERBS, WHEEL_VERBS},
    plugins::PluginActionRef,
    settings::ActionSpec,
    shortcut::ShortcutAction,
    wheels::{WheelApplicationOverride, WheelDefinition, WheelPosition, WheelSlot, Wheels},
    window_action::WindowAction,
};
use omnitrigger_sync::wheels::{Action, Data, Position, Slot, Wheel};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

fn project_action(slot: &WheelSlot) -> Option<Action> {
    if slot.scene.is_some() {
        return None;
    }
    Some(match &slot.action {
        ActionSpec::Notification => Action::Notification,
        ActionSpec::ShowSearch => Action::ShowSearch,
        ActionSpec::EditWheel {} => Action::EditWheel,
        ActionSpec::SendShortcut(shortcut)
            if shortcut.timing.is_default() && shortcut.validate().is_ok() =>
        {
            Action::Shortcut(shortcut.keys.clone())
        }
        ActionSpec::Plugin(reference) if reference.parameters.is_empty() => {
            Action::EaClip(Verb::from_reference(reference)?.id().into())
        }
        ActionSpec::Window(window) => Action::Window(
            serde_json::to_value(window.operation)
                .ok()?
                .as_str()?
                .into(),
        ),
        ActionSpec::Browser(BrowserAction {
            command,
            profile: None,
        }) => {
            if matches!(
                command,
                BrowserCommand::Call { .. } | BrowserCommand::NewTab { url: Some(_) }
            ) {
                return None;
            }
            let value = serde_json::to_value(command).ok()?;
            if value.as_object()?.len() != 1 {
                return None;
            }
            Action::Browser(value["operation"].as_str()?.into())
        }
        _ => return None,
    })
}

pub(super) fn portable_slot(slot: &WheelSlot) -> bool {
    project_action(slot).is_some()
}

fn eligible(slots: &[WheelSlot]) -> bool {
    if slots.first().is_some_and(|slot| slot.position.is_none()) {
        slots.iter().all(portable_slot)
    } else {
        slots.iter().any(portable_slot)
    }
}

/// 与网页轮盘遍历顺序一致。一个轮盘必须有可同步的通用布局，应用覆盖才能独立还原。
pub(super) fn portable_slots(wheels: &Wheels) -> Vec<bool> {
    let mut mask = Vec::new();
    for wheel in &wheels.wheels {
        let shared = eligible(&wheel.slots);
        mask.extend(wheel.slots.iter().map(|slot| shared && portable_slot(slot)));
        for app in &wheel.app_overrides {
            let include = shared && eligible(&app.slots);
            mask.extend(app.slots.iter().map(|slot| include && portable_slot(slot)));
        }
    }
    mask
}

fn project_layout(slots: &[WheelSlot]) -> Option<Vec<Slot>> {
    let mut public: Vec<_> = slots
        .iter()
        .filter_map(|slot| {
            let action = project_action(slot)?;
            Some(Slot {
                label: slot.label.clone(),
                action,
                position: slot.position.map(|p| Position {
                    ring: p.ring,
                    sector: p.sector,
                    sectors: p.sectors,
                    half_step: p.half_step,
                }),
            })
        })
        .collect();
    if public.is_empty() || (slots[0].position.is_none() && public.len() != slots.len()) {
        return None;
    }
    public.sort_by_key(|slot| slot.position.map(|p| (p.ring, p.sector)));
    Some(public)
}

pub(super) fn extract(wheels: &Wheels) -> Result<Data, String> {
    wheels.validate()?;
    let mut data = Data::default();
    for wheel in &wheels.wheels {
        let Some(slots) = project_layout(&wheel.slots) else {
            continue;
        };
        let apps = wheel
            .app_overrides
            .iter()
            .filter_map(|app| Some((app.process.clone(), project_layout(&app.slots)?)))
            .collect();
        let accent = serde_json::to_value(wheel.accent)
            .map_err(|_| "无法读取轮盘颜色。")?
            .as_str()
            .ok_or("轮盘颜色无效。")?
            .to_owned();
        data.wheels.insert(
            wheel.id.clone(),
            Wheel {
                name: wheel.name.clone(),
                accent,
                slots,
                apps,
            },
        );
    }
    data.validate()?;
    Ok(data)
}

fn restore_slot(slot: &Slot) -> Result<WheelSlot, String> {
    let action = match &slot.action {
        Action::Notification => ActionSpec::Notification,
        Action::ShowSearch => ActionSpec::ShowSearch,
        Action::EditWheel => ActionSpec::EditWheel {},
        Action::Shortcut(keys) => ActionSpec::SendShortcut(ShortcutAction::new(keys.clone())),
        Action::EaClip(id) => {
            let verb = HISTORY_VERBS
                .into_iter()
                .chain(WHEEL_VERBS)
                .find(|verb| verb.id() == id)
                .ok_or("无法识别云端的 EaClip 动作。")?;
            ActionSpec::Plugin(PluginActionRef::eaclip(verb))
        }
        Action::Window(name) => ActionSpec::Window(WindowAction {
            operation: serde_json::from_value(Value::String(name.clone()))
                .map_err(|_| "无法识别云端的窗口动作。")?,
        }),
        Action::Browser(name) => ActionSpec::Browser(BrowserAction {
            command: serde_json::from_value(json!({"operation": name}))
                .map_err(|_| "无法识别云端的浏览器动作。")?,
            profile: None,
        }),
    };
    Ok(WheelSlot {
        label: slot.label.clone(),
        action,
        position: slot.position.map(|p| WheelPosition {
            ring: p.ring,
            sector: p.sector,
            sectors: p.sectors,
            half_step: p.half_step,
        }),
        scene: None,
    })
}

fn restore_layout(old: &[WheelSlot], slots: &[Slot]) -> Result<Vec<WheelSlot>, String> {
    let incoming = slots
        .iter()
        .map(restore_slot)
        .collect::<Result<Vec<_>, _>>()?;
    if old.is_empty() {
        return Ok(incoming);
    }
    if !eligible(old) {
        return Err("已有同名的本机专用布局，请先调整名称或应用。".into());
    }
    if old[0].position.is_none() || incoming[0].position.is_none() {
        if old.iter().any(|slot| !portable_slot(slot)) {
            return Err("无法将含本机专用槽位的布局改为无方位布局。".into());
        }
        return Ok(incoming);
    }

    // 按圈和分区替换通用槽位，保留场景层以及原有本机顺序。新增位置追加到末尾。
    let mut available = BTreeMap::new();
    for slot in incoming {
        let pos = slot.position.ok_or("云端布局缺少方位。")?;
        available.insert((pos.ring, pos.sector), slot);
    }
    let mut restored = Vec::new();
    for slot in old {
        let pos = slot.position.ok_or("本机布局缺少方位。")?;
        let key = (pos.ring, pos.sector);
        if !portable_slot(slot) {
            if slot.scene.is_none() && available.contains_key(&key) {
                return Err(format!(
                    "第 {} 圈第 {} 格已有本机专用动作，请先移到其他位置。",
                    pos.ring + 1,
                    pos.sector + 1
                ));
            }
            if slots.iter().any(|item| {
                item.position.is_some_and(|p| {
                    p.ring == pos.ring && (p.sectors, p.half_step) != (pos.sectors, pos.half_step)
                })
            }) {
                return Err(format!(
                    "第 {} 圈的分区或偏移与本机专用槽位不兼容。",
                    pos.ring + 1
                ));
            }
            restored.push(slot.clone());
        } else if let Some(replacement) = available.remove(&key) {
            restored.push(replacement);
        }
    }
    restored.extend(available.into_values());
    Ok(restored)
}

fn restore_wheel(
    id: &str,
    old: Option<&WheelDefinition>,
    wheel: &Wheel,
) -> Result<WheelDefinition, String> {
    let slots = restore_layout(
        old.map(|w| w.slots.as_slice()).unwrap_or_default(),
        &wheel.slots,
    )?;
    let mut remaining: BTreeMap<_, _> = wheel
        .apps
        .iter()
        .map(|(name, slots)| (name.to_lowercase(), (name, slots)))
        .collect();
    let mut app_overrides = Vec::new();
    for app in old.into_iter().flat_map(|w| &w.app_overrides) {
        if let Some((process, slots)) = remaining.remove(&app.process.to_lowercase()) {
            app_overrides.push(WheelApplicationOverride {
                process: process.clone(),
                slots: restore_layout(&app.slots, slots)
                    .map_err(|e| format!("应用“{process}”{e}"))?,
            });
        } else if !eligible(&app.slots) {
            app_overrides.push(app.clone());
        } else if app.slots.iter().any(|slot| !portable_slot(slot)) {
            return Err(format!(
                "应用“{}”有本机专用槽位，无法直接删除整组布局。",
                app.process
            ));
        }
    }
    for (process, slots) in remaining.into_values() {
        app_overrides.push(WheelApplicationOverride {
            process: process.clone(),
            slots: restore_layout(&[], slots)?,
        });
    }
    Ok(WheelDefinition {
        id: id.to_owned(),
        name: wheel.name.clone(),
        accent: serde_json::from_value(Value::String(wheel.accent.clone()))
            .map_err(|_| "无法识别轮盘颜色。")?,
        slots,
        app_overrides,
    })
}

pub(super) fn restore(local: &Wheels, merged: &Data) -> Result<Wheels, String> {
    local.validate()?;
    merged.validate()?;
    let mut wheels = Vec::new();
    for old in &local.wheels {
        if let Some(wheel) = merged.wheels.get(&old.id) {
            wheels.push(
                restore_wheel(&old.id, Some(old), wheel)
                    .map_err(|e| format!("轮盘“{}”{e}", old.name))?,
            );
        } else if !eligible(&old.slots) {
            wheels.push(old.clone());
        } else if old
            .slots
            .iter()
            .chain(old.app_overrides.iter().flat_map(|app| &app.slots))
            .any(|slot| !portable_slot(slot))
        {
            return Err(format!("轮盘“{}”有本机专用槽位，无法直接删除。", old.name));
        }
    }
    for (id, wheel) in &merged.wheels {
        if !local.wheels.iter().any(|existing| existing.id == *id) {
            wheels.push(restore_wheel(id, None, wheel)?);
        }
    }
    let result = Wheels { wheels };
    result.validate()?;
    Ok(result)
}
