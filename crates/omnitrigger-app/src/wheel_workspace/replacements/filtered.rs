//! 按完整外部调用筛选，另存完整轮盘或当前应用。核对和提交都从原始快照重新生成副本。
mod application;
mod omit;
mod preselect;
mod quick;
mod remaining;
mod search;
#[cfg(test)]
mod tests;
mod ui;

use super::catalog::PresetKind;
use super::location::slot_location;
use super::*;
use crate::selection_actions::SearchSite;
use crate::wheel_workspace::filtered_identity;
use remaining::{Area, Remaining};
use std::rc::Rc;

const PAGE_SIZE: usize = 12;
// 一次只展开一项。候选量不受同页中前面各项的影响。
const MAX_CHOICES: usize = 192;

#[derive(Default)]
enum Pick {
    #[default]
    Keep,
    ManualKeep,
    Omit,
    BulkOmit,
    Replace(Rc<Candidate>),
    Preset(PresetKind, Rc<Candidate>),
    Individual(Vec<Row>),
}

impl Pick {
    fn replacement(&self) -> Option<&Candidate> {
        match self {
            Self::Replace(choice) | Self::Preset(_, choice) => Some(choice),
            _ => None,
        }
    }

    fn is_preset(&self) -> bool {
        matches!(self, Self::Preset(..))
    }
}

struct Row {
    group: ExternalGroup,
    pick: Pick,
    split_by_preset: bool,
}

impl Row {
    fn new(group: ExternalGroup, pick: Pick) -> Self {
        Self {
            group,
            pick,
            split_by_preset: false,
        }
    }

    // 只有整组处理能够原样保留决定时才提供合并，不覆盖已选替换。
    fn uniform_pick(&self) -> Option<Pick> {
        let Pick::Individual(parts) = &self.pick else {
            return None;
        };
        if parts.iter().all(|row| matches!(row.pick, Pick::Keep)) {
            Some(Pick::Keep)
        } else if parts.iter().all(|row| matches!(row.pick, Pick::ManualKeep)) {
            Some(Pick::ManualKeep)
        } else if parts.iter().all(|row| matches!(row.pick, Pick::Omit)) {
            Some(Pick::Omit)
        } else if parts.iter().all(|row| matches!(row.pick, Pick::BulkOmit)) {
            Some(Pick::BulkOmit)
        } else {
            None
        }
    }

    fn decisions(&self) -> &[Row] {
        match &self.pick {
            Pick::Individual(rows) => rows,
            _ => std::slice::from_ref(self),
        }
    }

    fn toggle_manual(&mut self, omit: bool) {
        // 已拆分的行只能逐格编辑。点批量省去项的“省去”可转为手选。
        self.pick = match (&self.pick, omit) {
            (Pick::Individual(_), _) => return,
            (Pick::ManualKeep, false) | (Pick::Omit, true) => Pick::Keep,
            (_, true) => Pick::Omit,
            (_, false) => Pick::ManualKeep,
        };
    }

    fn set_bulk_omission(&mut self, omit: bool) {
        match (&mut self.pick, omit) {
            (Pick::Individual(rows), _) => {
                for row in rows {
                    row.set_bulk_omission(omit);
                }
            }
            (Pick::Keep, true) => self.pick = Pick::BulkOmit,
            (Pick::BulkOmit, false) => self.pick = Pick::Keep,
            _ => {}
        }
    }
}

enum Step {
    Select,
    Cells(usize),
    Candidates {
        parent: Option<usize>,
        index: usize,
        choices: Rc<[Candidate]>,
        // 从逐格清单临时拆开的一组。只看候选就返回时，保留原来的整组选择。
        restore: Option<Pick>,
    },
    Review,
    Remaining {
        area: Area,
        review_page: usize,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PagePosition {
    view: &'static str,
    group: Option<usize>,
    page: usize,
}

pub(super) struct Draft {
    source: WheelDefinition,
    scope: ReplacementScope,
    id: String,
    name: String,
    rows: Vec<Row>,
    step: Step,
    page: usize,
    // 核对按逐格决定分页，不能从核对页序号反推进入前的组页。
    selection_page: usize,
    remaining: Remaining,
    app_only: bool,
    search_site: SearchSite,
    quick: Rc<quick::View>,
    direct: bool,
    reviewed: Option<WheelDefinition>,
    preview: Option<WheelDefinition>,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Counts {
    kept: usize,
    omitted: usize,
    replaced: usize,
    outside: usize,
}

impl Counts {
    fn from_rows(rows: &[Row]) -> Self {
        let mut counts = Self::default();
        for row in rows.iter().flat_map(Row::decisions) {
            let n = row.group.count;
            match row.pick {
                Pick::Keep | Pick::ManualKeep => counts.kept += n,
                Pick::Replace(_) | Pick::Preset(..) => counts.replaced += n,
                Pick::Omit | Pick::BulkOmit => counts.omitted += n,
                Pick::Individual(_) => unreachable!("只允许拆分整组"),
            }
        }
        counts
    }

    fn remaining(&self) -> usize {
        self.kept + self.outside
    }

    fn changed(&self) -> usize {
        self.omitted + self.replaced
    }
}

impl Draft {
    fn new(
        wheels: &Wheels,
        index: usize,
        scope: ReplacementScope,
        bindings: &[Binding],
    ) -> Result<Self, String> {
        let source = wheels.wheels.get(index).ok_or("请先选择轮盘。")?;
        let (id, name) = filtered_identity(wheels, bindings, &source.name)?;
        let rows: Vec<_> = scope
            .external_groups(source)
            .into_iter()
            .map(|group| Row::new(group, Pick::Keep))
            .collect();
        if rows.is_empty() {
            return Err("所选范围内没有外部动作。".into());
        }
        Ok(Self {
            source: source.clone(),
            scope,
            id,
            name,
            rows,
            step: Step::Select,
            page: 0,
            selection_page: 0,
            remaining: Remaining::default(),
            app_only: false,
            search_site: SearchSite::default(),
            quick: Rc::default(),
            direct: false,
            reviewed: None,
            preview: None,
        })
    }

    pub(super) fn scroll_id(&self) -> &'static str {
        let ids = match self.step {
            Step::Candidates { .. } => return "filter-copy-choices",
            Step::Cells(_) => ["filter-copy-cells-a", "filter-copy-cells-b"],
            Step::Select if self.quick_active() => return "filter-quick-options",
            Step::Select => ["filter-copy-rows-a", "filter-copy-rows-b"],
            Step::Review => ["filter-copy-review-a", "filter-copy-review-b"],
            Step::Remaining { area, .. } => match area {
                Area::Inside => ["filter-copy-inside-a", "filter-copy-inside-b"],
                Area::Outside => ["filter-copy-outside-a", "filter-copy-outside-b"],
            },
        };
        ids[self.page % 2]
    }

    fn counts(&self) -> Counts {
        let mut result = Counts::from_rows(&self.rows);
        if !self.app_only {
            result.outside = self.other_external_count();
        }
        result
    }

    fn selection(&self) -> &[Row] {
        match self.step {
            Step::Cells(parent)
            | Step::Candidates {
                parent: Some(parent),
                ..
            } => self.rows[parent].decisions(),
            _ => &self.rows,
        }
    }

    fn row_count(&self) -> usize {
        match self.step {
            Step::Remaining { area, .. } => self.remaining.rows(area).len(),
            Step::Review => self.rows.iter().map(|row| row.decisions().len()).sum(),
            _ => self.selection().len(),
        }
    }

    fn pages(&self) -> usize {
        self.row_count().div_ceil(PAGE_SIZE)
    }

    fn page_position(&self) -> PagePosition {
        PagePosition {
            view: self.scroll_id(),
            group: match self.step {
                Step::Cells(index) => Some(index),
                _ => None,
            },
            page: self.page,
        }
    }

    fn turn_page(&mut self, from: PagePosition, next: bool) -> bool {
        // 旧页的回调不能影响新页，尤其不能从筛选页跳过核对首页。
        if self.page_position() != from || matches!(self.step, Step::Candidates { .. }) {
            return false;
        }
        if next && self.page + 1 < self.pages() {
            self.page += 1;
        } else if !next && self.page > 0 {
            self.page -= 1;
        } else {
            return false;
        }
        true
    }

    fn back(&mut self) {
        match self.step {
            Step::Candidates {
                parent,
                ref mut restore,
                ..
            } if self.quick.visible => {
                if let (Some(index), Some(previous)) = (parent, restore.take()) {
                    self.rows[index].pick = previous;
                }
                self.step = Step::Select;
            }
            Step::Candidates { parent, .. } => self.step = parent.map_or(Step::Select, Step::Cells),
            Step::Cells(index) => {
                self.step = Step::Select;
                self.page = index / PAGE_SIZE;
            }
            Step::Review => {
                self.remaining = Remaining::default();
                self.reviewed = None;
                self.preview = None;
                self.step = Step::Select;
                self.page = self.selection_page;
            }
            Step::Remaining { review_page, .. } => {
                self.step = Step::Review;
                self.page = review_page;
            }
            Step::Select => {}
        }
    }

    fn open_cells(&mut self, index: usize, catalog: &Catalog<'_>) -> Result<(), String> {
        let _ = self.split_group(index, catalog)?;
        self.step = Step::Cells(index);
        self.page = 0;
        Ok(())
    }

    fn split_group(&mut self, index: usize, catalog: &Catalog<'_>) -> Result<Option<Pick>, String> {
        let Some(row) = self
            .rows
            .get_mut(index)
            .filter(|row| matches!(self.step, Step::Select) && row.group.count > 1)
        else {
            return Err("请先选择含多个格子的外部动作。".into());
        };
        if !matches!(row.pick, Pick::Individual(_)) {
            let mut parts = Vec::with_capacity(row.group.count);
            let mut labels = HashSet::new();
            for &cell in &row.group.cells {
                let group = row
                    .group
                    .for_cell(&self.source, cell)
                    .ok_or("原格子已变化，请重新筛选。")?;
                // 整组可以匹配同一调用的不同名称。拆开后不能把别的格子的候选悄悄带过来。
                let pick = match &row.pick {
                    Pick::Keep => Pick::Keep,
                    Pick::ManualKeep => Pick::ManualKeep,
                    Pick::Omit => Pick::Omit,
                    Pick::BulkOmit => Pick::BulkOmit,
                    Pick::Replace(choice) | Pick::Preset(_, choice) => {
                        if labels.insert(group.label.clone())
                            && !catalog
                                .choices_up_to(&group, MAX_CHOICES)
                                .is_some_and(|choices| choices.contains(choice))
                        {
                            if self.quick.visible {
                                return Err("整组替换不适用于每个格名。请点“查看原轮盘”，在右侧先将这组改为保留或省去，再逐格处理。".into());
                            }
                            return Err(
                                "已选替换不适用于所有格子的名称。请先选保留或省去，再逐格选择。"
                                    .into(),
                            );
                        }
                        if let Pick::Preset(kind, _) = row.pick {
                            Pick::Preset(kind, Rc::clone(choice))
                        } else {
                            Pick::Replace(Rc::clone(choice))
                        }
                    }
                    Pick::Individual(_) => unreachable!(),
                };
                parts.push(Row::new(group, pick));
            }
            return Ok(Some(std::mem::replace(
                &mut row.pick,
                Pick::Individual(parts),
            )));
        }
        Ok(None)
    }

    fn rejoin(&mut self, index: usize) {
        if let Some(row) = self
            .rows
            .get_mut(index)
            .filter(|_| matches!(self.step, Step::Select))
        {
            if let Some(pick) = row.uniform_pick() {
                row.pick = pick;
                row.split_by_preset = false;
            }
        }
    }

    fn editable_rows(&mut self) -> Option<&mut [Row]> {
        match self.step {
            Step::Select => Some(&mut self.rows),
            Step::Cells(parent) => {
                let Pick::Individual(rows) = &mut self.rows[parent].pick else {
                    return None;
                };
                Some(rows)
            }
            _ => None,
        }
    }

    /// 当前范围所有页的待选格和可撤销格。手选、预选均不计入。
    fn bulk_counts(&self) -> (usize, usize) {
        let (mut pending, mut bulk) = (0, 0);
        for row in self.selection().iter().flat_map(Row::decisions) {
            match row.pick {
                Pick::Keep => pending += row.group.count,
                Pick::BulkOmit => bulk += row.group.count,
                _ => {}
            }
        }
        (pending, bulk)
    }

    fn set_omitted(&mut self, index: Option<usize>, omit: bool) {
        let Some(rows) = self.editable_rows() else {
            return;
        };
        if let Some(index) = index {
            if let Some(row) = rows.get_mut(index) {
                row.toggle_manual(omit);
            }
        } else {
            for row in rows {
                row.set_bulk_omission(omit);
            }
        }
        self.refresh_quick();
    }

    fn open_choices(&mut self, index: usize, catalog: &Catalog<'_>) -> Result<(), String> {
        let parent = match self.step {
            Step::Select => None,
            Step::Cells(parent) => Some(parent),
            _ => return Err("请返回筛选页再选择。".into()),
        };
        let Some(row) = self
            .selection()
            .get(index)
            .filter(|row| !matches!(row.pick, Pick::Individual(_)))
        else {
            return Err("当前项已改变，请重新选择。".into());
        };
        let choices = catalog
            .choices_up_to(&row.group, MAX_CHOICES)
            .ok_or("这一项的候选过多，请保留原动作或省去这项，另存后再单独处理。")?;
        self.step = Step::Candidates {
            parent,
            index,
            choices: choices.into(),
            restore: None,
        };
        Ok(())
    }

    fn choose(&mut self, choice: usize) {
        let Step::Candidates {
            parent,
            index,
            choices,
            ..
        } = &self.step
        else {
            return;
        };
        if let Some(candidate) = choices.get(choice) {
            let rows = match parent {
                None => &mut self.rows,
                Some(parent) => {
                    let Pick::Individual(rows) = &mut self.rows[*parent].pick else {
                        return;
                    };
                    rows
                }
            };
            rows[*index].pick = Pick::Replace(Rc::new(candidate.clone()));
            if self.quick.visible {
                self.step = Step::Select;
            } else {
                self.back();
            }
        }
    }

    fn verify_groups(&self) -> Result<(), String> {
        let current = self.scope.external_groups(&self.source);
        if !current.iter().eq(self.rows.iter().map(|row| &row.group)) {
            return Err("外部动作范围已变化，请重新筛选。".into());
        }
        for row in &self.rows {
            if let Pick::Individual(parts) = &row.pick {
                // 每个原始格子只能有一个决定。即使是“保留”，也不能有重复、缺漏或跨组错位。
                if parts.len() != row.group.cells.len()
                    || parts.iter().zip(&row.group.cells).any(|(part, cell)| {
                        !part.group.individual
                            || part.group.cells.as_slice() != [*cell]
                            || matches!(part.pick, Pick::Individual(_))
                            || !part.group.matches_source(&self.source, &self.scope)
                    })
                {
                    return Err(format!("“{}”的格子已变化，请重新筛选。", row.group.label));
                }
            }
        }
        Ok(())
    }

    fn build(
        &self,
        wheels: &Wheels,
        index: usize,
        scope: &ReplacementScope,
        bindings: &[Binding],
        scenes: &CompiledScenes,
        unavailable: impl Fn(&ActionSpec) -> Option<String>,
    ) -> Result<WheelDefinition, String> {
        if self.scope != *scope || wheels.wheels.get(index) != Some(&self.source) {
            return Err("原轮盘或范围已改变，请返回列表重新筛选。".into());
        }
        let (id, name) = self.identity(self.app_only, wheels, bindings)?;
        if self.id != id || self.name != name {
            return Err("副本名称或标识已变化，请重新筛选。".into());
        }
        self.verify_groups()?;
        let counts = self.counts();
        if counts.changed() == 0 && !self.app_only {
            return Err("请先省去或替换至少一项外部动作。".into());
        }
        let catalog = Catalog::new(wheels, bindings).for_filter(self.search_site);
        let mut presets = preselect::PresetChoices::new(&catalog);
        let mut copy = self.source.clone();
        copy.id = id;
        copy.name = name;
        let mut replaced = 0;
        let mut omissions = Vec::new();
        for row in self.rows.iter().flat_map(Row::decisions) {
            let group = &row.group;
            match &row.pick {
                Pick::Individual(_) => unreachable!("分格选择已核对并展开"),
                Pick::Keep | Pick::ManualKeep => {}
                Pick::Omit | Pick::BulkOmit => omissions.push(group),
                Pick::Replace(choice) | Pick::Preset(_, choice) => {
                    let current = if let Pick::Preset(kind, _) = row.pick {
                        preselect::allows_layout(group, &choice.action)
                            && presets.get(kind, group).as_deref() == Some(choice.as_ref())
                    } else {
                        catalog
                            .choices_up_to(group, MAX_CHOICES)
                            .is_some_and(|choices| choices.contains(choice))
                    };
                    if !current {
                        return Err(format!("“{}”的替换候选已变化，请重新选择。", group.label));
                    }
                    if let Some(reason) = group
                        .mismatch(scenes, &choice.action)
                        .map(str::to_owned)
                        .or_else(|| unavailable(&choice.action))
                    {
                        return Err(format!("“{}”无法替换。{reason}", group.label));
                    }
                    // 先按原始序号写入副本，所有替换都通过后再一次移除，不能边删边定位。
                    for &cell in &group.cells {
                        let slot = cell
                            .get_mut(&mut copy)
                            .ok_or("格子已不存在，请重新筛选。")?;
                        if slot.action != group.action {
                            return Err("格子对应的动作已变化，请重新筛选。".into());
                        }
                        slot.action.clone_from(&choice.action);
                        replaced += 1;
                    }
                }
            }
        }
        if replaced != counts.replaced {
            return Err("可替换的格子数有变化，请重新核对。".into());
        }
        if omit::omit(&mut copy, scope, &omissions, scenes)? != counts.omitted {
            return Err("可省去的格子数有变化，请重新核对。".into());
        }
        if self.app_only {
            // 换完和删完才能提取应用，所有原始 Cell 仍按原轮盘的布局序号索引。
            self.retain_application(&mut copy)?;
        }
        copy.validate()?;
        crate::wheel_scenes::check_wheel(&copy, scenes)?;
        Ok(copy)
    }
}

impl Workspace {
    pub(super) fn start_filtered_copy(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.wheels_error.is_some() || self.wheel_cell.is_some() {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &mut self.wheel_replacements else {
            return;
        };
        if panel.batch.is_some() || panel.review.is_some() || panel.filtered.is_some() {
            return;
        }
        match Draft::new(
            &self.wheels,
            index,
            panel.scope(self.wheel_scope.as_ref()),
            self.triggers.bindings(),
        ) {
            Ok(draft) => {
                panel.filtered = Some(draft);
                self.error = None;
                self.reset_external_scroll();
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn check_filtered_copy(&mut self, save: bool, cx: &mut Context<Self>) {
        if self.page != crate::Page::Wheels
            || self.recording
            || self.wheel_cell.is_some()
            || self.wheels_error.is_some()
        {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &self.wheel_replacements else {
            return;
        };
        let Some(draft) = &panel.filtered else {
            return;
        };
        if (save && !draft.can_save()) || (!save && !matches!(draft.step, Step::Select)) {
            return;
        }
        let scope = panel.scope(self.wheel_scope.as_ref());
        let result = draft.build(
            &self.wheels,
            index,
            &scope,
            self.triggers.bindings(),
            &self.wheel_scenes,
            |action| self.replacement_unavailable(action),
        );
        match result {
            Err(error) => self.error = Some(error),
            Ok(copy) if !save => {
                self.error = None;
                let view = crate::wheel_workspace::scope_view(
                    &copy,
                    self.wheel_scope.as_ref(),
                    &self.wheel_scenes,
                );
                if let Some(draft) = self.filtered_mut() {
                    draft.start_review(&copy);
                    draft.preview = Some(view);
                    draft.reviewed = Some(copy);
                    self.reset_external_scroll();
                }
            }
            Ok(copy) => {
                if draft.reviewed.as_ref() != Some(&copy) {
                    self.error = Some("副本内容已变化，请返回筛选页重新核对。".into());
                    cx.notify();
                    return;
                }
                let remaining = draft.counts().remaining();
                let id = copy.id.clone();
                let name = copy.name.clone();
                let switch = self.wheel_name.read(cx).text_ref() == draft.source.name.as_str()
                    && self.wheel_copy_target.read(cx).text_ref().is_empty();
                let destination = self
                    .wheel_scope
                    .clone()
                    .filter(|scope| self.wheel_scope_choices(&copy).contains(scope));
                let mut proposed = self.wheels.clone();
                proposed.wheels.push(copy);
                // 即使未使用触发器候选，写盘前也要核对是否出现指向新 ID 的绑定。
                if self.commit_replacements(proposed, true, cx) {
                    self.wheel_replacements = None;
                    if switch {
                        self.select_wheel(id, cx);
                        self.set_wheel_scope(destination, cx);
                    }
                    self.status = format!(
                        "已另存“{name}”，未绑定呼出组合。副本有 {remaining} 个直接外部动作格。"
                    );
                }
            }
        }
        cx.notify();
    }

    fn filtered_mut(&mut self) -> Option<&mut Draft> {
        self.wheel_replacements.as_mut()?.filtered.as_mut()
    }
}
