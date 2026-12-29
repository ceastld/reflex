//! 命令行只列出可复核的普通格。提案复用同一份候选，不接收动作参数和任意槽位。
use super::{
    chrome, common::Batch, direct, layout, retire, settings, ActionSpec, Plan, Verb,
    WheelDefinition,
};
use crate::{
    selection_actions::{SearchSite, SelectionAction},
    wheel_workspace::{application_binding, chrome_links, chrome_picker},
    wheels::{WheelPosition, WheelSlot},
};
use omnitrigger_core::{canonical_process_name, ExcludedApplications};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

mod batches;
pub(in crate::reflex_home) use batches::{local_batches, remaining_batch};
mod cleanup;
pub(in crate::reflex_home) use cleanup::SettingsCleanup;
mod extras;
mod notes;
mod quick;
pub(in crate::reflex_home) use quick::QuickFilter;
mod runtime;
pub(crate) use runtime::wheel_local_actions;
#[cfg(test)]
pub(super) mod tests;
mod trial;
pub(crate) use trial::Trial;

const MAX_BATCH: usize = 32;

/// 核对页里的临时选择，勾选和替代方式都以原方案的行号为准。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::reflex_home) struct Picks {
    pub(in crate::reflex_home) skipped: BTreeSet<usize>,
    pub(in crate::reflex_home) alternatives: BTreeMap<usize, Verb>,
    pub(in crate::reflex_home) extra: Option<Extras>,
    notes: notes::Targets,
}

/// 用户另行核对的旧入口。索引与原方案分开，只有主动勾选的行才参与保存。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::reflex_home) struct Extras {
    pub(super) rows: Vec<Row>,
    pub(super) selected: BTreeSet<usize>,
    pub(super) alternate_page: Option<(usize, Route)>,
}

impl Picks {
    pub(super) fn selected_rows<'a>(&self, rows: &'a [Row]) -> Vec<&'a Row> {
        selected_rows(rows, &self.skipped)
    }

    pub(super) fn all_selected<'a>(&'a self, rows: &'a [Row]) -> Vec<&'a Row> {
        self.raw_selected(rows)
            .into_iter()
            .map(|row| self.note_row(row))
            .collect()
    }

    fn raw_selected<'a>(&'a self, rows: &'a [Row]) -> Vec<&'a Row> {
        let mut selected = self.selected_rows(rows);
        if let Some(extra) = &self.extra {
            selected.extend(extra.selected.iter().filter_map(|&i| extra.rows.get(i)));
        }
        selected
    }
}

fn selected_rows<'a>(rows: &'a [Row], skipped: &BTreeSet<usize>) -> Vec<&'a Row> {
    rows.iter()
        .enumerate()
        .filter_map(|(i, row)| (!skipped.contains(&i)).then_some(row))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub before: WheelDefinition,
    pub after: WheelDefinition,
    pub rows: Vec<Row>,
}

impl Change {
    /// 确认、保存和撤销共用替换、新增、清空的数量。
    pub(super) fn counts(&self) -> (usize, usize, usize) {
        Row::counts(&self.rows)
    }

    /// 每个原「选中收藏」格只提供与其布局相符的一种免复制方式。
    pub(super) fn alternative(&self, i: usize) -> Option<Verb> {
        let row = self.rows.get(i)?;
        if row.route != Route::EaClip(Verb::CollectCopy) {
            return None;
        }
        match row.quick_replacement(&self.before)?.1 {
            Route::EaClip(verb) => Some(verb),
            _ => None,
        }
    }

    pub(super) fn allows_text(&self, i: usize) -> bool {
        self.alternative(i) == Some(Verb::CollectSelection)
    }

    pub(super) fn effective_rows(&self, picks: &Picks) -> Vec<Row> {
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .map(|row| picks.note_row(row).clone())
            .collect();
        for (&i, &verb) in &picks.alternatives {
            if self.alternative(i) == Some(verb) {
                rows[i].route = Route::EaClip(verb);
            }
        }
        rows
    }

    pub(super) fn picked(
        &self,
        picks: &Picks,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Result<Change, String> {
        let raw = self.plan_picks(picks, bindings, excluded)?;
        let mut change = picks.plan_notes(self, raw, bindings, excluded)?;
        if picks.alternatives.is_empty() {
            return Ok(change);
        }
        let stale = "收藏入口已变化，请重新核对。";
        if picks
            .alternatives
            .iter()
            .any(|(&i, &verb)| self.alternative(i) != Some(verb))
        {
            return Err(stale.into());
        }
        // 额外行可插在原行之间，清空也会移动格子。只认原行身份和完整方位。
        for (&i, &verb) in &picks.alternatives {
            if picks.skipped.contains(&i) {
                continue;
            }
            let row = change
                .rows
                .iter_mut()
                .find(|row| **row == self.rows[i])
                .ok_or(stale)?;
            let slots = match &row.process {
                None => &mut change.after.slots,
                Some(process) => {
                    &mut change
                        .after
                        .app_overrides
                        .iter_mut()
                        .find(|app| app.process == *process)
                        .ok_or(stale)?
                        .slots
                }
            };
            let slot = slots
                .iter_mut()
                .find(|s| s.scene.is_none() && s.position == Some(row.position))
                .ok_or(stale)?;
            if slot.action != direct(Verb::CollectCopy)
                || slot.label != Verb::CollectCopy.wheel_label()
            {
                return Err(stale.into());
            }
            row.route = Route::EaClip(verb);
            slot.label = verb.wheel_label().into();
            slot.action = direct(verb);
        }
        change.after.validate()?;
        Ok(change)
    }

    /// 按原核对行筛选，不能按提案提交顺序或显示名称重新对应格子。
    pub(super) fn subset(
        &self,
        skipped: &BTreeSet<usize>,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Result<Change, String> {
        let changed = "轮盘入口已变化，请重新核对。";
        if skipped
            .last()
            .is_some_and(|&index| index >= self.rows.len())
        {
            return Err(changed.into());
        }
        let selected = selected_rows(&self.rows, skipped);
        let entries: Vec<_> = selected
            .iter()
            .map(|row| row.entry(&self.before.id))
            .collect();
        let change = plan(&self.before, bindings, excluded, &entries)?;
        if change.rows.iter().ne(selected) {
            return Err(changed.into());
        }
        Ok(change)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub process: Option<String>,
    pub label: String,
    pub position: WheelPosition,
    pub added: bool,
    pub route: Route,
}

pub(super) fn layout_name(process: Option<&str>) -> &str {
    match process {
        None => "通用布局",
        Some(name) if name.eq_ignore_ascii_case("@desktop") => "桌面",
        Some(name) => name,
    }
}

impl Row {
    /// 返回精确的旧调用和免复制目标。直接核对和待确认方案共用同一套预选条件。
    fn quick_replacement<'a>(&self, wheel: &'a WheelDefinition) -> Option<(&'a ActionSpec, Route)> {
        if self.added || self.route.clears() {
            return None;
        }
        let target = if self.route == Route::EaClip(Verb::CollectCopy) {
            if self.label != Verb::CollectSelection.wheel_label() {
                return None;
            }
            Route::EaClip(match self.process.as_deref() {
                Some(p) if p.eq_ignore_ascii_case("@desktop") => Verb::SaveSelectedFiles,
                Some(p) if p.starts_with('@') => return None,
                Some(p) if canonical_process_name(p)? == "explorer" => Verb::SaveSelectedFiles,
                _ => Verb::CollectSelection,
            })
        } else {
            self.route
        };
        let slots = match &self.process {
            None => &wheel.slots,
            Some(process) => {
                &wheel
                    .app_overrides
                    .iter()
                    .find(|a| a.process == *process)?
                    .slots
            }
        };
        let (index, slot) = slots.iter().enumerate().find(|(_, slot)| {
            slot.position == Some(self.position) && slot.scene.is_none() && slot.label == self.label
        })?;
        super::legacy_id(&slot.action)?;
        distinct_position(slots, index, target).then_some((&slot.action, target))
    }

    pub(super) fn counts<'a>(rows: impl IntoIterator<Item = &'a Row>) -> (usize, usize, usize) {
        let (mut replaced, mut added, mut cleared) = (0, 0, 0);
        for row in rows {
            if row.added {
                added += 1;
            } else if row.route.clears() {
                cleared += 1;
            } else {
                replaced += 1;
            }
        }
        (replaced, added, cleared)
    }

    fn entry(&self, wheel: &str) -> Value {
        let operation = if self.route.clears() {
            "clear"
        } else if self.added {
            "add"
        } else {
            "replace"
        };
        json!({"wheel_route": {
            "wheel": wheel, "process": self.process, "operation": operation,
            "action": self.route.id(), "position": self.position,
        }})
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    EaClip(Verb),
    EditWheel,
    ClearDesktopPage,
    ClearDisabledHide,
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
    pub(super) fn clears(self) -> bool {
        matches!(self, Self::ClearDesktopPage | Self::ClearDisabledHide)
    }

    pub(crate) fn replacement_label(self) -> Option<&'static str> {
        match self {
            Self::EditWheel => Some(retire::EDIT_LABEL),
            Self::EaClip(
                verb @ (Verb::ReopenList
                | Verb::NewNote
                | Verb::SearchFavorites
                | Verb::OpenFavorites
                | Verb::CollectCopy
                | Verb::SavePageLink
                | Verb::SaveTypedLink
                | Verb::SaveSelectedLink
                | Verb::SaveSelectedFiles),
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
            Self::ClearDesktopPage
            | Self::ClearDisabledHide
            | Self::EaClip(Verb::SaveTypedLink) => process.eq_ignore_ascii_case("@desktop"),
            Self::EditWheel
            | Self::EaClip(Verb::NewNote | Verb::SearchFavorites | Verb::OpenFavorites) => true,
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
            _ => true,
        };
        supported
            && application_binding(bindings, wheel_id, process)
                .is_some_and(|binding| binding.enabled)
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::EaClip(verb) => verb.id(),
            Self::EditWheel => "edit-wheel",
            Self::ClearDesktopPage => "clear-desktop-page",
            Self::ClearDisabledHide => "clear-disabled-hide",
            Self::SearchPrefix => "search-google-hk-128",
            Self::OpenLinks => "open-links",
            Self::Chrome(ChromeRoute::OpenBlank) => "chrome-open-blank",
            Self::Chrome(ChromeRoute::CopyUrl) => "chrome-copy-url",
            Self::Chrome(ChromeRoute::CopyMarkdown) => "chrome-copy-markdown",
            Self::Chrome(ChromeRoute::CopyTitleUrl) => "chrome-copy-title-url",
        }
    }

    pub(crate) fn action(self) -> Option<ActionSpec> {
        Some(match self {
            Self::ClearDesktopPage | Self::ClearDisabledHide => return None,
            Self::EaClip(verb) => direct(verb),
            Self::EditWheel => ActionSpec::EditWheel {},
            Self::SearchPrefix => ActionSpec::Selection(SelectionAction::SearchPrefixOrOpenFile {
                url: SearchSite::GoogleHk.template().to_owned(),
            }),
            Self::OpenLinks => ActionSpec::Selection(SelectionAction::OpenLinks {}),
            Self::Chrome(ChromeRoute::OpenBlank) => chrome_links::BLANK.action(),
            Self::Chrome(ChromeRoute::CopyUrl) => chrome_links::LINKS[0].action(),
            Self::Chrome(ChromeRoute::CopyMarkdown) => chrome_links::LINKS[1].action(),
            Self::Chrome(ChromeRoute::CopyTitleUrl) => chrome_links::LINKS[2].action(),
        })
    }
}

struct Candidate {
    entry: Value,
    row: Row,
    layout: usize,
    index: Option<usize>,
}

pub(super) fn distinct_position(slots: &[WheelSlot], index: usize, route: Route) -> bool {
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
        let duplicate = match route {
            Route::EditWheel => retire::edit_target(other),
            Route::EaClip(verb)
                if matches!(
                    verb,
                    Verb::CollectSelection | Verb::FileMenu | Verb::ClipToggle | Verb::Bookmarks
                ) || route.replacement_label().is_some() =>
            {
                retire::plugin_target(other, verb)
            }
            _ => false,
        };
        if duplicate {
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
        let row = Row {
            process,
            label: slot.label.clone(),
            position,
            added: index.is_none(),
            route,
        };
        found.push(Candidate {
            entry: row.entry(&wheel.id),
            row,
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
        .chain(retire::route_cells(wheel))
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
        .filter(|c| !c.row.route.clears())
        .map(|c| c.entry)
        .collect()
}

pub(crate) fn cleanup(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
) -> Vec<Value> {
    candidates(wheel, bindings, excluded)
        .into_iter()
        .filter(|c| c.row.route.clears())
        .map(|c| c.entry)
        .collect()
}

pub(crate) fn plan(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
    changes: &[Value],
) -> Result<Change, String> {
    if changes.is_empty() {
        return Err("请选择至少一个轮盘入口。".into());
    }
    let candidates = candidates(wheel, bindings, excluded);
    let mut selected = vec![false; candidates.len()];
    let mut positions = HashSet::new();
    let mut list_layouts = HashSet::new();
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
    let mut removals = Vec::new();
    for (candidate, picked) in candidates.into_iter().zip(selected) {
        if !picked {
            continue;
        }
        let slots = match candidate.layout {
            0 => &mut after.slots,
            n => &mut after.app_overrides[n - 1].slots,
        };
        match (candidate.index, candidate.row.route.action()) {
            (Some(index), Some(action)) => {
                slots[index].action = action;
                if let Some(label) = candidate.row.route.replacement_label() {
                    slots[index].label = label.to_owned();
                }
            }
            (None, Some(action)) => slots.push(WheelSlot {
                label: candidate.row.label.clone(),
                position: Some(candidate.row.position),
                scene: None,
                action,
            }),
            (Some(index), None) => removals.push((candidate.layout, index)),
            (None, None) => return Err("清空需要明确的原格。".into()),
        }
        rows.push(candidate.row);
    }
    // 替换全部沿用原下标。最后倒序清空，避免移动后续仍待替换的格子。
    removals.sort_unstable();
    for (layout, index) in removals.into_iter().rev() {
        let app = layout
            .checked_sub(1)
            .and_then(|i| after.app_overrides.get_mut(i))
            .filter(|app| app.process.eq_ignore_ascii_case("@desktop"))
            .ok_or("只能清空桌面布局中已核对的旧格。")?;
        if app.slots.iter().filter(|s| s.scene.is_none()).count() <= 1 {
            return Err("桌面布局至少要保留一个普通格。".into());
        }
        app.slots.remove(index);
    }
    after.validate()?;
    Ok(Change {
        before: wheel.clone(),
        after,
        rows,
    })
}
