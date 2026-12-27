//! 一键预选只修改待核对的草稿。名称匹配、实际可选性、逐格范围各自核对。
use super::*;

/// 目录和可用性在一次操作内固定。相同名称共用候选，布局与场景仍逐项检查。
pub(super) struct NativeChoices<'a, 'w> {
    catalog: &'a Catalog<'w>,
    by_name: HashMap<String, Option<Rc<Candidate>>>,
}

impl<'a, 'w> NativeChoices<'a, 'w> {
    pub(super) fn new(catalog: &'a Catalog<'w>) -> Self {
        Self {
            catalog,
            by_name: HashMap::new(),
        }
    }

    pub(super) fn get(&mut self, group: &ExternalGroup) -> Option<Rc<Candidate>> {
        if group.labels.len() != 1 {
            return None;
        }
        self.by_name
            .entry(group.label.trim().to_owned())
            .or_insert_with(|| self.catalog.native_choice(group, MAX_CHOICES).map(Rc::new))
            .clone()
    }
}

impl Row {
    /// 多名称或跨布局的同一调用可能只有部分格子适合替换，不能拿其中一个名称套用整组。
    fn suggest(
        &mut self,
        source: &WheelDefinition,
        native: &mut NativeChoices<'_, '_>,
        scenes: &CompiledScenes,
        available: &impl Fn(&ActionSpec) -> bool,
    ) -> Result<usize, String> {
        if let Pick::Individual(rows) = &mut self.pick {
            let mut changed = 0;
            for row in rows {
                changed += row.suggest(source, native, scenes, available)?;
            }
            return Ok(changed);
        }
        if !matches!(self.pick, Pick::Keep) {
            return Ok(0);
        }
        if self.group.labels.len() == 1 {
            let Some(choice) = native
                .get(&self.group)
                .filter(|choice| available(&choice.action))
            else {
                return Ok(0);
            };
            if self.group.mismatch(scenes, &choice.action).is_none() {
                self.pick = Pick::Preset(choice);
                return Ok(self.group.count);
            }
        }
        if self.group.count <= 1 {
            return Ok(0);
        }
        let mut parts = Vec::with_capacity(self.group.count);
        let mut changed = 0;
        for &cell in &self.group.cells {
            let group = self
                .group
                .for_cell(source, cell)
                .ok_or("原格子已变化，请重新筛选。")?;
            let mut part = Row::new(group, Pick::Keep);
            changed += part.suggest(source, native, scenes, available)?;
            parts.push(part);
        }
        if changed > 0 {
            self.pick = Pick::Individual(parts);
            self.split_by_preset = true;
        }
        Ok(changed)
    }

    fn clear_presets(&mut self) {
        match &mut self.pick {
            Pick::Preset(_) => self.pick = Pick::Keep,
            Pick::Individual(parts) => {
                for row in parts.iter_mut() {
                    row.clear_presets();
                }
                // 仅还原由预选自动拆开的组。不能抹掉预选之后做的逐格选择。
                if self.split_by_preset && parts.iter().all(|row| matches!(row.pick, Pick::Keep)) {
                    self.pick = Pick::Keep;
                    self.split_by_preset = false;
                }
            }
            _ => {}
        }
    }
}

impl Draft {
    pub(super) fn preset_count(&self) -> usize {
        self.selection()
            .iter()
            .flat_map(Row::decisions)
            .filter(|row| row.pick.is_preset())
            .map(|row| row.group.count)
            .sum()
    }

    pub(super) fn preselect(
        &mut self,
        catalog: &Catalog<'_>,
        scenes: &CompiledScenes,
        available: impl Fn(&ActionSpec) -> bool,
    ) -> Result<usize, String> {
        self.verify_groups()?;
        let rows = match self.step {
            Step::Select => &mut self.rows,
            Step::Cells(parent) => {
                let Some(Row {
                    pick: Pick::Individual(rows),
                    ..
                }) = self.rows.get_mut(parent)
                else {
                    return Err("逐格选择已变化，请返回筛选页。".into());
                };
                rows
            }
            _ => return Err("请返回筛选页再预选。".into()),
        };
        let mut native = NativeChoices::new(catalog);
        let mut changed = 0;
        for row in rows {
            changed += row.suggest(&self.source, &mut native, scenes, &available)?;
        }
        Ok(changed)
    }

    pub(super) fn undo_presets(&mut self) {
        if let Some(rows) = self.editable_rows() {
            for row in rows {
                row.clear_presets();
            }
        }
    }
}

impl Workspace {
    pub(super) fn toggle_filtered_presets(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.wheel_cell.is_some() || self.wheels_error.is_some() {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = self.wheel_replacements.as_ref() else {
            return;
        };
        let Some(draft) = panel.filtered.as_ref() else {
            return;
        };
        if !matches!(draft.step, Step::Select | Step::Cells(_)) {
            return;
        }
        if panel.scope(self.wheel_scope.as_ref()) != draft.scope
            || self.wheels.wheels.get(index) != Some(&draft.source)
        {
            self.error = Some("原轮盘或范围已改变，请重新筛选。".into());
            cx.notify();
            return;
        }
        let count = draft.preset_count();
        self.error = None;
        if count > 0 {
            if let Some(draft) = self.filtered_mut() {
                draft.undo_presets();
                self.status = format!("已撤销 {count} 格预选，手动选择保留。");
            }
        } else {
            // 暂时取出草稿，复用与手动选择相同的依赖检查。此处不提交、不调用插件。
            let Some(mut draft) = self
                .wheel_replacements
                .as_mut()
                .and_then(|p| p.filtered.take())
            else {
                return;
            };
            let result = draft.preselect(
                &Catalog::new(&self.wheels, self.triggers.bindings()),
                &self.wheel_scenes,
                |action| self.replacement_unavailable(action).is_none(),
            );
            if let Some(panel) = self.wheel_replacements.as_mut() {
                panel.filtered = Some(draft);
            }
            match result {
                Ok(0) => {
                    self.status =
                        "没有可预选的内置动作。请检查格名、布局和浏览器连接器，或手动选择。".into()
                }
                Ok(n) => {
                    self.status =
                        format!("已预选 {n} 格内置动作。请核对实际操作和搜索站点，确认后另存副本。")
                }
                Err(reason) => self.error = Some(reason),
            }
        }
        cx.notify();
    }
}
