//! 停用旧启动器时只投影到原格。未能确认的入口由调用方禁用，不分配新槽位。
use super::{candidates, settings, ExcludedApplications, Route, Verb, WheelDefinition, WheelSlot};
use crate::{
    legacy_wheel::legacy_id, reflex_home::direct::history_sources, wheel_scenes::WheelSlotKey,
};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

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
        }
    }
    if origins.is_empty() {
        return HashMap::new();
    }
    candidates(wheel, bindings, excluded)
        .into_iter()
        .filter_map(|candidate| {
            let index = candidate.index?;
            let row = candidate.row;
            let (source, target) = row.quick_replacement(wheel)?;
            origins.get(&legacy_id(source)?)?.as_ref()?;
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
                position: Some(row.position),
                scene: None,
            };
            Some((key, replacement))
        })
        .collect()
}
