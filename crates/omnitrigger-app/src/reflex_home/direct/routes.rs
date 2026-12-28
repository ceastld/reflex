//! 命令行只列出可复核的普通格。提案复用同一份候选，不接收动作参数和任意槽位。
use super::{common::Batch, direct, settings, ActionSpec, Plan, Verb, WheelDefinition};
use crate::{
    selection_actions::{SearchSite, SelectionAction},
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
    pub route: Route,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    EaClip(Verb),
    SearchPrefix,
    OpenLinks,
}

impl Route {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::EaClip(verb) => verb.id(),
            Self::SearchPrefix => "search-google-hk-128",
            Self::OpenLinks => "open-links",
        }
    }

    pub(crate) fn action(self) -> ActionSpec {
        match self {
            Self::EaClip(verb) => direct(verb),
            Self::SearchPrefix => ActionSpec::Selection(SelectionAction::SearchPrefixOrOpenFile {
                url: SearchSite::GoogleHk.template().to_owned(),
            }),
            Self::OpenLinks => ActionSpec::Selection(SelectionAction::OpenLinks {}),
        }
    }
}

struct Candidate {
    entry: Value,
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
    let mut offer = |layout: usize, index: Option<usize>, slot: &WheelSlot, route: Route| {
        let Some(position) = slot.position else {
            return;
        };
        let process = layout
            .checked_sub(1)
            .map(|i| wheel.app_overrides[i].process.clone());
        let added = index.is_none();
        let operation = if added { "add" } else { "replace" };
        let entry = json!({"wheel_route": {
            "wheel": wheel.id, "process": process, "operation": operation,
            "action": route.id(), "position": position,
        }});
        found.push(Candidate {
            entry,
            row: Row {
                process,
                label: slot.label.clone(),
                position,
                added,
                route,
            },
            layout,
            index,
        });
    };
    let history = Plan::independent(wheel)
        .into_iter()
        .flat_map(|plan| plan.cells)
        .filter(|cell| !cell.scene)
        .map(|cell| (cell.layout, cell.index, Route::EaClip(cell.verb)));
    for (layout, index, route) in history.chain(Batch::route_cells(wheel)) {
        let slots = match layout {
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
        let slot = &slots[index];
        let Some(position) = slot.position else {
            continue;
        };
        if slots.iter().enumerate().any(|(i, other)| {
            i != index
                && (other.label.trim() == slot.label
                    || other
                        .position
                        .is_some_and(|p| p.ring == position.ring && p.sector == position.sector))
        }) {
            continue;
        }
        offer(layout, Some(index), slot, route);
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
                offer(i + 1, None, &slot, Route::EaClip(verb));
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
        .map(|c| c.entry)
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
            .position(|c| &c.entry == change)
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
        let action = candidate.row.route.action();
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
