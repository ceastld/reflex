//! 按完整外部调用筛选，始终另存整个轮盘。核对和提交都从原始快照重新生成副本。
mod omit;
#[cfg(test)]
mod tests;
mod ui;

use super::*;
use crate::wheel_workspace::filtered_identity;

const PAGE_SIZE: usize = 12;
// 一次只展开一项。候选量不受同页中前面各项的影响。
const MAX_CHOICES: usize = 192;

#[derive(Default)]
enum Pick {
    #[default]
    Keep,
    Omit,
    Replace(Box<Candidate>),
}

struct Row {
    group: ExternalGroup,
    pick: Pick,
}

enum Step {
    Select,
    Candidates {
        index: usize,
        choices: Vec<Candidate>,
    },
    Review,
}

pub(super) struct Draft {
    source: WheelDefinition,
    scope: ReplacementScope,
    id: String,
    name: String,
    rows: Vec<Row>,
    step: Step,
    page: usize,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Counts {
    kept: usize,
    omitted: usize,
    replaced: usize,
    outside: usize,
}

impl Counts {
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
            .map(|group| Row {
                group,
                pick: Pick::Keep,
            })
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
        })
    }

    pub(super) fn scroll_id(&self) -> &'static str {
        match (&self.step, self.page % 2) {
            (Step::Candidates { .. }, _) => "filter-copy-choices",
            (Step::Select, 0) => "filter-copy-rows-a",
            (Step::Select, _) => "filter-copy-rows-b",
            (Step::Review, 0) => "filter-copy-review-a",
            (Step::Review, _) => "filter-copy-review-b",
        }
    }

    fn counts(&self) -> Counts {
        let mut result = Counts::default();
        for row in &self.rows {
            let n = row.group.count;
            match row.pick {
                Pick::Keep => result.kept += n,
                Pick::Replace(_) => result.replaced += n,
                Pick::Omit => result.omitted += n,
            }
        }
        if self.scope != ReplacementScope::All {
            result.outside = layouts(&self.source)
                .map(|(layout, slots)| {
                    slots
                        .iter()
                        .filter(|s| {
                            matches!(s.action, ActionSpec::External(_))
                                && !self.scope.includes(layout, s)
                        })
                        .count()
                })
                .sum();
        }
        result
    }

    fn set_omitted(&mut self, index: Option<usize>, omit: bool) {
        if !matches!(self.step, Step::Select) {
            return;
        }
        for (i, row) in self.rows.iter_mut().enumerate() {
            // 整批只切换仍保留原调用的项，不能覆盖逐项选择的替代动作。
            if index == Some(i) || (index.is_none() && !matches!(row.pick, Pick::Replace(_))) {
                row.pick = if omit { Pick::Omit } else { Pick::Keep };
            }
        }
    }

    fn open_choices(&mut self, index: usize, catalog: &Catalog<'_>) -> Result<(), String> {
        let Some(row) = self
            .rows
            .get(index)
            .filter(|_| matches!(self.step, Step::Select))
        else {
            return Err("当前项已改变，请重新选择。".into());
        };
        let choices = catalog
            .choices_up_to(&row.group, MAX_CHOICES)
            .ok_or("这一项的候选过多，请保留原动作或省去这项，另存后再单独处理。")?;
        self.step = Step::Candidates { index, choices };
        Ok(())
    }

    fn choose(&mut self, choice: usize) {
        let Step::Candidates { index, choices } = &self.step else {
            return;
        };
        if let Some(candidate) = choices.get(choice) {
            self.rows[*index].pick = Pick::Replace(Box::new(candidate.clone()));
            self.step = Step::Select;
        }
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
        let (id, name) = filtered_identity(wheels, bindings, &self.source.name)?;
        if self.id != id || self.name != name {
            return Err("副本名称或标识已变化，请重新筛选。".into());
        }
        let counts = self.counts();
        if counts.changed() == 0 {
            return Err("请先省去或替换至少一项外部动作。".into());
        }
        let catalog = Catalog::new(wheels, bindings);
        let mut changes = Vec::new();
        let mut omissions = Vec::new();
        for row in &self.rows {
            let group = &row.group;
            match &row.pick {
                Pick::Keep => {}
                Pick::Omit => omissions.push(group),
                Pick::Replace(choice) => {
                    if !catalog
                        .choices_up_to(group, MAX_CHOICES)
                        .is_some_and(|choices| choices.contains(choice))
                    {
                        return Err(format!("“{}”的替换候选已变化，请重新选择。", group.label));
                    }
                    if let Some(reason) = group
                        .mismatch(scenes, &choice.action)
                        .map(str::to_owned)
                        .or_else(|| unavailable(&choice.action))
                    {
                        return Err(format!("“{}”无法替换。{reason}", group.label));
                    }
                    changes.push((&group.action, &choice.action));
                }
            }
        }
        let mut copy = self.source.clone();
        copy.id = id;
        copy.name = name;
        if !changes.is_empty() && scope.replace_many(&mut copy, &changes)? != counts.replaced {
            return Err("可替换的格子数有变化，请重新核对。".into());
        }
        if omit::omit(&mut copy, scope, &omissions, scenes)? != counts.omitted {
            return Err("可省去的格子数有变化，请重新核对。".into());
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
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn check_filtered_copy(&mut self, save: bool, cx: &mut Context<Self>) {
        if self.recording || self.wheel_cell.is_some() || self.wheels_error.is_some() {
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
        if !matches!(
            (&draft.step, save),
            (Step::Select, false) | (Step::Review, true)
        ) || (save && draft.page + 1 != draft.rows.len().div_ceil(PAGE_SIZE))
        {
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
            Ok(_) if !save => {
                self.error = None;
                if let Some(copy) = self.filtered_mut() {
                    copy.step = Step::Review;
                    copy.page = 0;
                }
            }
            Ok(copy) => {
                let remaining = draft.counts().remaining();
                let id = copy.id.clone();
                let name = copy.name.clone();
                let destination = self
                    .wheel_scope
                    .clone()
                    .filter(|scope| self.wheel_scope_choices(&copy).contains(scope));
                let mut proposed = self.wheels.clone();
                proposed.wheels.push(copy);
                // 即使未使用触发器候选，写盘前也要核对是否出现指向新 ID 的绑定。
                if self.commit_replacements(proposed, true, cx) {
                    self.select_wheel(id, cx);
                    self.set_wheel_scope(destination, cx);
                    self.status = format!(
                        "已另存“{name}”，未绑定呼出组合。副本还有 {remaining} 个外部动作格。"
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
