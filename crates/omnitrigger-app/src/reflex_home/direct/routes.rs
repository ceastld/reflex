//! 命令行只列出可复核的普通格。提案复用同一份候选，不接收动作参数和任意槽位。
use super::{direct, settings, ActionSpec, Plan, Verb, WheelDefinition};
use crate::{
    wheel_workspace::chrome_picker,
    wheels::{WheelPosition, WheelSlot},
};
use omnitrigger_core::{canonical_process_name, ExcludedApplications};
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub before: WheelDefinition,
    pub after: WheelDefinition,
    pub rows: Vec<Row>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub process: Option<String>,
    pub label: String,
    pub position: WheelPosition,
    pub added: bool,
    pub verb: Verb,
}

struct Candidate {
    route: Value,
    row: Row,
    layout: usize,
    index: Option<usize>,
}

fn candidates(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
) -> Vec<Candidate> {
    let mut found = Vec::new();
    if !bindings.iter().any(|b| {
        b.enabled && matches!(&b.action, ActionSpec::ShowWheel(w) if w.wheel_id == wheel.id)
    }) {
        return found;
    }
    let mut offer = |layout: usize, index: Option<usize>, slot: &WheelSlot, verb: Verb| {
        let Some(position) = slot.position else {
            return;
        };
        let process = layout
            .checked_sub(1)
            .map(|i| wheel.app_overrides[i].process.clone());
        let added = index.is_none();
        let operation = if added { "add" } else { "replace" };
        let route = json!({"wheel_route": {
            "wheel": wheel.id, "process": process, "operation": operation,
            "action": verb.id(), "position": position,
        }});
        found.push(Candidate {
            route,
            row: Row {
                process,
                label: slot.label.clone(),
                position,
                added,
                verb,
            },
            layout,
            index,
        });
    };
    if let Some(plan) = Plan::independent(wheel) {
        for cell in plan.cells.iter().filter(|cell| !cell.scene) {
            let slots = match cell.layout {
                0 => &wheel.slots,
                n => {
                    let app = &wheel.app_overrides[n - 1];
                    let image = if app.process.eq_ignore_ascii_case("@desktop") {
                        "explorer.exe"
                    } else {
                        &app.process
                    };
                    if canonical_process_name(image)
                        .is_some_and(|name| excluded.names().contains(&name))
                    {
                        continue;
                    }
                    &app.slots
                }
            };
            let slot = &slots[cell.index];
            let Some(position) = slot.position else {
                continue;
            };
            if slots.iter().enumerate().any(|(i, other)| {
                i != cell.index
                    && (other.label.trim() == slot.label
                        || other.position.is_some_and(|p| {
                            p.ring == position.ring && p.sector == position.sector
                        }))
            }) {
                continue;
            }
            offer(cell.layout, Some(cell.index), slot, cell.verb);
        }
    }
    // 轮盘已无旧动作时，仍可在已有 Chrome 布局补缺项。沿用原方位，不另行重排。
    let chrome = chrome_picker::history_trigger(bindings, excluded, &wheel.id).and_then(|_| {
        wheel
            .app_overrides
            .iter()
            .position(|a| a.process.eq_ignore_ascii_case("chrome.exe"))
    });
    if let Some(i) = chrome {
        for slot in chrome_picker::history_additions(wheel) {
            let ActionSpec::Plugin(reference) = &slot.action else {
                continue;
            };
            if let Some(verb @ (Verb::FileMenu | Verb::ClipToggle)) =
                Verb::from_reference(reference)
            {
                offer(i + 1, None, &slot, verb);
            }
        }
    }
    found
}

pub(crate) fn list(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
) -> Vec<Value> {
    candidates(wheel, bindings, excluded)
        .into_iter()
        .map(|c| c.route)
        .collect()
}

pub(crate) fn plan(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
    changes: &[Value],
) -> Result<Change, String> {
    let candidates = candidates(wheel, bindings, excluded);
    let mut selected = vec![false; candidates.len()];
    if changes.is_empty() {
        return Err("请选择至少一个轮盘入口。".into());
    }
    for change in changes {
        let index = candidates
            .iter()
            .position(|c| &c.route == change)
            .ok_or("轮盘入口不在当前候选中，请重新核对。")?;
        if std::mem::replace(&mut selected[index], true) {
            return Err("方案中重复选择了同一个轮盘入口。".into());
        }
    }
    let mut after = wheel.clone();
    let mut rows = Vec::new();
    for (candidate, picked) in candidates.into_iter().zip(selected) {
        if !picked {
            continue;
        }
        let slots = match candidate.layout {
            0 => &mut after.slots,
            n => &mut after.app_overrides[n - 1].slots,
        };
        let action = direct(candidate.row.verb);
        match candidate.index {
            Some(index) => slots[index].action = action,
            None => slots.push(WheelSlot {
                label: candidate.row.label.clone(),
                position: Some(candidate.row.position),
                scene: None,
                action,
            }),
        }
        rows.push(candidate.row);
    }
    after.validate()?;
    Ok(Change {
        before: wheel.clone(),
        after,
        rows,
    })
}
