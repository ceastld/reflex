//! 命令行只列出可复核的普通格。提案复用同一份候选，不接收动作参数和任意槽位。
use super::{
    chrome, common::Batch, direct, layout, settings, ActionSpec, Plan, Verb, WheelDefinition,
};
use crate::{
    selection_actions::{SearchSite, SelectionAction},
    wheel_workspace::{application_binding, chrome_links, chrome_picker},
    wheels::{WheelPosition, WheelSlot},
};
use omnitrigger_core::{canonical_process_name, ExcludedApplications};
use serde_json::{json, Value};
use std::collections::HashSet;

#[cfg(test)]
pub(super) mod tests;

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
    Chrome(ChromeRoute),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChromeRoute {
    OpenBlank,
    CopyUrl,
    CopyMarkdown,
    CopyTitleUrl,
}

impl Route {
    pub(crate) fn replacement_label(self) -> Option<&'static str> {
        match self {
            Self::EaClip(
                verb @ (Verb::ReopenList
                | Verb::CollectCopy
                | Verb::SavePageLink
                | Verb::SaveSelectedLink),
            ) => Some(verb.wheel_label()),
            _ => None,
        }
    }

    // 通用布局没有预定应用。只核对明确的应用布局，运行时仍须确认窗口和实际选区。
    fn allows_application(
        self,
        bindings: &[settings::Binding],
        wheel_id: &str,
        process: &str,
    ) -> bool {
        let supported = match self {
            Self::EaClip(Verb::CollectCopy) => {
                process.eq_ignore_ascii_case("@desktop")
                    || crate::eaclip::collect_copy::supports_application(process)
            }
            Self::EaClip(Verb::SavePageLink) => process.eq_ignore_ascii_case("chrome.exe"),
            Self::EaClip(Verb::SaveSelectedLink) => {
                canonical_process_name(process).is_some_and(|name| {
                    !matches!(
                        name.as_str(),
                        "omnitrigger" | "cliphost-app" | "cliphost-gpui"
                    )
                })
            }
            _ => return true,
        };
        supported
            && application_binding(bindings, wheel_id, process)
                .is_some_and(|binding| binding.enabled)
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::EaClip(verb) => verb.id(),
            Self::SearchPrefix => "search-google-hk-128",
            Self::OpenLinks => "open-links",
            Self::Chrome(ChromeRoute::OpenBlank) => "chrome-open-blank",
            Self::Chrome(ChromeRoute::CopyUrl) => "chrome-copy-url",
            Self::Chrome(ChromeRoute::CopyMarkdown) => "chrome-copy-markdown",
            Self::Chrome(ChromeRoute::CopyTitleUrl) => "chrome-copy-title-url",
        }
    }

    pub(crate) fn action(self) -> ActionSpec {
        match self {
            Self::EaClip(verb) => direct(verb),
            Self::SearchPrefix => ActionSpec::Selection(SelectionAction::SearchPrefixOrOpenFile {
                url: SearchSite::GoogleHk.template().to_owned(),
            }),
            Self::OpenLinks => ActionSpec::Selection(SelectionAction::OpenLinks {}),
            Self::Chrome(ChromeRoute::OpenBlank) => chrome_links::BLANK.action(),
            Self::Chrome(ChromeRoute::CopyUrl) => chrome_links::LINKS[0].action(),
            Self::Chrome(ChromeRoute::CopyMarkdown) => chrome_links::LINKS[1].action(),
            Self::Chrome(ChromeRoute::CopyTitleUrl) => chrome_links::LINKS[2].action(),
        }
    }
}

struct Candidate {
    entry: Value,
    row: Row,
    layout: usize,
    index: Option<usize>,
}

fn distinct_position(slots: &[WheelSlot], index: usize, route: Route) -> bool {
    let slot = &slots[index];
    let Some(position) = slot.position else {
        return false;
    };
    slots.iter().enumerate().all(|(i, other)| {
        if i == index {
            return true;
        }
        if other
            .position
            .is_some_and(|p| p.ring == position.ring && p.sector == position.sector)
        {
            return false;
        }
        // 改名后的目标也不能与隐藏格重名，旧版引用或附加参数都算已经放置。
        if route.replacement_label().is_some_and(|name| {
            other.label.trim() == name
                || matches!(&other.action, ActionSpec::Plugin(reference)
                    if reference.plugin_id == crate::eaclip::ID && reference.action_id == route.id())
        }) {
            return false;
        }
        if other.label.trim() != slot.label.trim() {
            return true;
        }
        // 桌面的内外圈可分别确认，另一个同名普通格必须是同一旧调用或已经换好的目标。
        matches!(route, Route::EaClip(Verb::Reopen | Verb::ReopenList))
            && other.scene.is_none()
            && other.label == slot.label
            && (other.action == slot.action || other.action == direct(Verb::Reopen))
    })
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
    let chrome_layout =
        chrome_picker::history_trigger(bindings, excluded, &wheel.id).and_then(|_| {
            wheel
                .app_overrides
                .iter()
                .position(|a| a.process.eq_ignore_ascii_case("chrome.exe"))
        });
    let pages = chrome_layout.into_iter().flat_map(|i| {
        chrome::browser_routes(wheel).map(move |(index, route)| (i + 1, index, route))
    });
    let desktop = application_binding(bindings, &wheel.id, "@desktop")
        .filter(|binding| binding.enabled)
        .into_iter()
        .flat_map(|_| layout::desktop_routes(wheel));
    for (layout, index, route) in history
        .chain(Batch::route_cells(wheel))
        .chain(pages)
        .chain(desktop)
    {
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
                    || !route.allows_application(bindings, &wheel.id, &app.process)
                {
                    continue;
                }
                &app.slots
            }
        };
        if distinct_position(slots, index, route) {
            offer(layout, Some(index), &slots[index], route);
        }
    }
    // 轮盘已无旧动作时，仍可在已有 Chrome 布局补缺项。沿用原方位，不另行重排。
    if let Some(i) = chrome_layout {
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
    let mut positions = HashSet::new();
    let mut list_layouts = HashSet::new();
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
        let candidate = &candidates[index];
        let position = candidate.row.position;
        if !positions.insert((candidate.layout, position.ring, position.sector)) {
            return Err("同一个轮盘格只能选择一种改法。".into());
        }
        if candidate.row.route == Route::EaClip(Verb::ReopenList)
            && !list_layouts.insert(candidate.layout)
        {
            return Err("同一个布局只能设置一个「重开列表」。".into());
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
            Some(index) => {
                slots[index].action = action;
                if let Some(label) = candidate.row.route.replacement_label() {
                    slots[index].label = label.to_owned();
                }
            }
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
