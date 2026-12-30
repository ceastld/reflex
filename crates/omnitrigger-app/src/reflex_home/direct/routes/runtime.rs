//! 停用旧启动器时只投影到原格。未能确认的入口由调用方禁用，不分配新槽位。
use super::{candidates, settings, ExcludedApplications, Route, Verb, WheelDefinition, WheelSlot};
use crate::{
    legacy_wheel::{direct_quicker_call, legacy_id, quicker_history},
    reflex_home::direct::history_sources,
    wheel_scenes::WheelSlotKey,
    wheel_workspace::position_slots,
    ActionSpec,
};
use std::{borrow::Cow, collections::HashMap};

#[cfg(test)]
mod tests;

// 手填命令、附加参数、停用入口里的编号只能否决替代，不能成为来源。
fn conflicting_id(arg: &str) -> Option<uuid::Uuid> {
    const PREFIX: &str = "quicker:runaction:";
    let arg = arg.trim();
    if !arg.get(..PREFIX.len())?.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    uuid::Uuid::parse_str(arg.get(PREFIX.len()..PREFIX.len() + 36)?).ok()
}

// 旧均分格没有方位，不能直接交给按圈和扇区复核的候选逻辑。
// 只为包含文件菜单或剪贴板旧调用的布局构造临时方位，保留原始下标。
fn for_matching(wheel: &WheelDefinition) -> Cow<'_, WheelDefinition> {
    let needs_positions = |slots: &[WheelSlot]| {
        slots[0].position.is_none() && slots.iter().any(|s| quicker_history(s).is_some())
    };
    let mut result = Cow::Borrowed(wheel);
    if needs_positions(&wheel.slots) {
        position_slots(&mut result.to_mut().slots);
    }
    for (index, app) in wheel.app_overrides.iter().enumerate() {
        if needs_positions(&app.slots) {
            position_slots(&mut result.to_mut().app_overrides[index].slots);
        }
    }
    result
}

pub(crate) fn wheel_local_actions(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
) -> HashMap<WheelSlotKey, WheelSlot> {
    if wheel.validate().is_err() {
        return HashMap::new();
    }
    // 人工核对时可以逐格决定。运行时只接受整盘用途和完整旧调用都一致的编号。
    let mut origins = HashMap::new();
    for slot in history_sources::slots(wheel) {
        if let Some(id) = legacy_id(&slot.action) {
            let source = Some((&slot.label, &slot.action));
            let previous = origins.entry(id).or_insert(source);
            if *previous != source {
                *previous = None;
            }
        } else if direct_quicker_call(&slot.action) {
            let args = match &slot.action {
                ActionSpec::External(entry) => &entry.command.args,
                ActionSpec::Command(command) => &command.args,
                _ => continue,
            };
            for id in args.iter().filter_map(|arg| conflicting_id(arg)) {
                origins.insert(id, None);
            }
        }
    }
    if origins.is_empty() {
        return HashMap::new();
    }
    let checked = for_matching(wheel);
    candidates(&checked, bindings, excluded)
        .into_iter()
        .filter_map(|candidate| {
            let index = candidate.index?;
            let row = candidate.row;
            let (source, target) = row.quick_replacement(&checked)?;
            origins.get(&legacy_id(source)?)?.as_ref()?;
            let original = match candidate.layout {
                0 => &wheel.slots[index],
                n => &wheel.app_overrides[n - 1].slots[index],
            };
            if original.position.is_none() {
                // 均分布局只接管这两类明确的旧调用，不把临时方位用于其他候选。
                let verb = quicker_history(original)?;
                if target != Route::EaClip(verb) {
                    return None;
                }
            }
            match target {
                Route::EditWheel
                | Route::EaClip(
                    Verb::ClipToggle
                    | Verb::FileMenu
                    | Verb::Bookmarks
                    | Verb::CollectSelection
                    | Verb::SavePageLink
                    | Verb::SaveSelectedLink
                    | Verb::SaveTypedLink
                    | Verb::OpenFavorites,
                ) => {}
                Route::EaClip(Verb::SaveSelectedFiles)
                    if row.process.as_deref().is_some_and(|p| {
                        p.eq_ignore_ascii_case("@desktop") || p.eq_ignore_ascii_case("explorer.exe")
                    }) => {}
                // 方案允许同一个重开调用分内外圈逐格改。自动替代不能替用户选其中一个。
                Route::EaClip(Verb::ReopenList)
                    if wheel
                        .override_for_process(Some("@desktop"))?
                        .slots
                        .iter()
                        .filter(|slot| slot.label.trim() == row.label)
                        .count()
                        == 1 => {}
                _ => return None,
            }
            let key = WheelSlotKey::new(wheel, row.process.as_deref(), index);
            let replacement = WheelSlot {
                label: target
                    .replacement_label()
                    .map(str::to_owned)
                    .unwrap_or(row.label),
                action: target.action()?,
                position: original.position,
                scene: None,
            };
            Some((key, replacement))
        })
        .collect()
}
