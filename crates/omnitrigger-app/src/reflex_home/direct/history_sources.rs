//! 独立迁移按完整旧调用核对来源。不确定用途时保留原格，仍可在编辑器逐格选择。
use super::{routes, ActionSpec, Verb, WheelDefinition};
use crate::{
    legacy_wheel::{quicker_history, quicker_launcher},
    wheels::WheelSlot,
};

pub(super) fn slots(wheel: &WheelDefinition) -> impl Iterator<Item = &WheelSlot> {
    wheel
        .slots
        .iter()
        .chain(wheel.app_overrides.iter().flat_map(|app| &app.slots))
}

fn named_launcher(slot: &WheelSlot, label: &str) -> bool {
    slot.label.trim() == label
        && matches!(&slot.action, ActionSpec::External(call) if quicker_launcher(call))
}

// source 已通过标准单编号校验。其他格即使停用或带额外参数，也可能复用该编号。
fn shares_id(slot: &WheelSlot, source: &ActionSpec) -> bool {
    let (ActionSpec::External(other), ActionSpec::External(source)) = (&slot.action, source) else {
        return false;
    };
    quicker_launcher(other)
        && source.command.args.first().is_some_and(|id| {
            other
                .command
                .args
                .iter()
                .any(|arg| arg.eq_ignore_ascii_case(id))
        })
}

pub(super) fn shares_clipboard_id(wheel: &WheelDefinition, menu: &ActionSpec) -> bool {
    slots(wheel).any(|slot| named_launcher(slot, "剪贴板") && shares_id(slot, menu))
}

pub(super) fn clipboard(wheel: &WheelDefinition) -> Option<&ActionSpec> {
    history(wheel, Verb::ClipToggle)
}

/// 同名启动器必须是同一完整调用，其他用途不能复用该编号。
pub(super) fn history(wheel: &WheelDefinition, verb: Verb) -> Option<&ActionSpec> {
    let first = slots(wheel).find(|slot| quicker_history(slot) == Some(verb))?;
    slots(wheel)
        .all(|slot| {
            if named_launcher(slot, &first.label) {
                slot.label == first.label && slot.action == first.action
            } else {
                !shares_id(slot, &first.action)
            }
        })
        .then_some(&first.action)
}

pub(super) fn for_layout<'a>(
    slots: &[WheelSlot],
    package: Option<&'a ActionSpec>,
    external: Option<&'a ActionSpec>,
) -> Option<&'a ActionSpec> {
    let Some(index) = slots.iter().position(|slot| named_launcher(slot, "剪贴板")) else {
        return package;
    };
    let source = external?;
    if slots.iter().enumerate().any(|(i, other)| {
        i != index && (matches!(other.label.trim(), "剪贴板" | "剪贴板历史" | "切换剪贴板历史")
            || matches!(&other.action, ActionSpec::Plugin(reference)
                if reference.plugin_id == crate::eaclip::ID && reference.action_id == Verb::ClipToggle.id()))
    }) {
        return None;
    }
    // 均分格可由首页按快照原下标确认。显式方位还需排除同位的场景格。
    let slot = &slots[index];
    (slot.position.is_none()
        || routes::distinct_position(slots, index, routes::Route::EaClip(Verb::ClipToggle)))
    .then_some(source)
}
