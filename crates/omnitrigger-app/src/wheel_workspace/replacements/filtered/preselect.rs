//! 一键预选只修改待核对的草稿。名称匹配、实际可选性、逐格范围各自核对。
use super::*;

/// 目录和可用性在一次操作内固定。相同名称共用候选，布局与场景仍逐项检查。
pub(super) struct PresetChoices<'a, 'w> {
    catalog: &'a Catalog<'w>,
    by_name: HashMap<(PresetKind, String), Option<Rc<Candidate>>>,
}

impl<'a, 'w> PresetChoices<'a, 'w> {
    pub(super) fn new(catalog: &'a Catalog<'w>) -> Self {
        Self {
            catalog,
            by_name: HashMap::new(),
        }
    }

    pub(super) fn get(&mut self, kind: PresetKind, group: &ExternalGroup) -> Option<Rc<Candidate>> {
        if group.labels.len() != 1 {
            return None;
        }
        self.by_name
            .entry((kind, group.label.trim().to_owned()))
            .or_insert_with(|| {
                self.catalog
                    .preset_choice(kind, group, MAX_CHOICES)
                    .map(Rc::new)
            })
            .clone()
    }
}

// 链接与文字草稿都使用原 Chrome 网页。通用格即使允许 Chrome，也留给用户手选。
// 非 Chrome 专属布局和场景仍由 group.mismatch 统一检查。
pub(super) fn allows_layout(group: &ExternalGroup, action: &ActionSpec) -> bool {
    !eaclip_choice(action).is_some_and(chrome_links::page_collection)
        || group.cells.iter().all(|cell| cell.layout != 0)
}

#[derive(Default)]
pub(super) struct Pending {
    pub ready: usize,
    pub search: usize,
    pub waiting: usize,
    pub connector: bool,
    pub names: Vec<String>,
}

fn page_in_scope(
    layout: Option<&str>,
    slot: &WheelSlot,
    scenes: &CompiledScenes,
    requires_app: bool,
) -> bool {
    match layout {
        Some(process) if chrome_links::is_other_app(process) => return false,
        None if requires_app => return false,
        _ => {}
    }
    !slot
        .scene
        .as_deref()
        .is_some_and(|scene| chrome_links::scene_excludes_chrome(scenes, scene))
}

impl Row {
    /// 多名称或跨布局的同一调用可能只有部分格子适合替换，不能拿其中一个名称套用整组。
    fn suggest(
        &mut self,
        source: &WheelDefinition,
        kind: PresetKind,
        presets: &mut PresetChoices<'_, '_>,
        scenes: &CompiledScenes,
        available: &impl Fn(&ActionSpec) -> bool,
    ) -> Result<usize, String> {
        if let Pick::Individual(rows) = &mut self.pick {
            let mut changed = 0;
            for row in rows {
                changed += row.suggest(source, kind, presets, scenes, available)?;
            }
            return Ok(changed);
        }
        if !matches!(self.pick, Pick::Keep) {
            return Ok(0);
        }
        if self.group.labels.len() == 1 {
            let Some(choice) = presets
                .get(kind, &self.group)
                .filter(|choice| available(&choice.action))
            else {
                return Ok(0);
            };
            if allows_layout(&self.group, &choice.action)
                && self.group.mismatch(scenes, &choice.action).is_none()
            {
                self.pick = Pick::Preset(kind, choice);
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
            changed += part.suggest(source, kind, presets, scenes, available)?;
            parts.push(part);
        }
        if changed > 0 {
            self.pick = Pick::Individual(parts);
            self.split_by_preset = true;
        }
        Ok(changed)
    }

    fn clear_presets(&mut self, kind: PresetKind) {
        match &mut self.pick {
            Pick::Preset(source, _) if *source == kind => self.pick = Pick::Keep,
            Pick::Individual(parts) => {
                for row in parts.iter_mut() {
                    row.clear_presets(kind);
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
    /// 只用原格子的名称和范围做说明。即使未启用插件，也能看见要核对哪些动作。
    pub(super) fn eaclip_matches(&self, scenes: &CompiledScenes) -> Vec<(Verb, usize)> {
        // None 表示没有同名格，Some(0) 表示有同名格但布局或场景不适合预选。
        let mut counts = [None; WHEEL_VERBS.len()];
        for cell in self.selection().iter().flat_map(|row| &row.group.cells) {
            let Some((layout, slot)) = cell.get(&self.source) else {
                continue;
            };
            let label = slot.label.trim();
            let Some(i) = WHEEL_VERBS
                .iter()
                .position(|verb| replacement_verb(*verb) && verb.wheel_label() == label)
            else {
                continue;
            };
            let count = counts[i].get_or_insert(0);
            if chrome_links::page_collection(WHEEL_VERBS[i])
                && !page_in_scope(layout, slot, scenes, true)
            {
                continue;
            }
            *count += 1;
        }
        WHEEL_VERBS
            .into_iter()
            .zip(counts)
            .filter_map(|(verb, count)| Some((verb, count?)))
            .collect()
    }

    /// 只借用原格判断范围，避免每帧为多名称的调用重建逐格分组、复制外部命令。
    /// 安装状态可能变化。只在本次统计中复用同名候选的可用性。
    pub(super) fn pending_presets(
        &self,
        kind: PresetKind,
        catalog: &Catalog<'_>,
        scenes: &CompiledScenes,
        available: impl Fn(&ActionSpec) -> bool,
    ) -> Pending {
        let mut by_name = HashMap::new();
        let mut pending = Pending::default();
        for row in self.selection().iter().flat_map(Row::decisions) {
            if !matches!(row.pick, Pick::Keep) {
                continue;
            }
            for cell in &row.group.cells {
                let Some((layout, slot)) = cell.get(&self.source) else {
                    continue;
                };
                let label = slot.label.trim();
                let Some((action, ready)) = by_name.entry(label).or_insert_with(|| {
                    catalog
                        .preset_hint(kind, label, MAX_CHOICES)
                        .map(|action| (action, None))
                }) else {
                    continue;
                };
                let page = chrome_links::needs_chrome_page(action);
                if page && !page_in_scope(layout, slot, scenes, kind == PresetKind::EaClip) {
                    continue;
                }
                if *ready.get_or_insert_with(|| available(action)) {
                    pending.ready += 1;
                    if matches!(action, ActionSpec::Selection(selection) if SearchSite::of(selection).is_some())
                    {
                        pending.search += 1;
                    }
                } else {
                    pending.waiting += 1;
                    pending.connector |= page;
                    if pending.names.len() < 5
                        && !pending
                            .names
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(label))
                    {
                        pending.names.push(label.to_owned());
                    }
                }
            }
        }
        pending
    }

    pub(super) fn preset_count(&self, kind: PresetKind) -> usize {
        self.selection()
            .iter()
            .flat_map(Row::decisions)
            .filter(|row| matches!(row.pick, Pick::Preset(source, _) if source == kind))
            .map(|row| row.group.count)
            .sum()
    }

    pub(super) fn preselect(
        &mut self,
        kind: PresetKind,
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
        let mut presets = PresetChoices::new(catalog);
        let mut changed = 0;
        for row in rows {
            changed += row.suggest(&self.source, kind, &mut presets, scenes, &available)?;
        }
        self.refresh_quick();
        Ok(changed)
    }

    pub(super) fn undo_presets(&mut self, kind: PresetKind) {
        if let Some(rows) = self.editable_rows() {
            for row in rows {
                row.clear_presets(kind);
            }
            self.refresh_quick();
        }
    }
}

impl Workspace {
    pub(super) fn change_filtered_presets(
        &mut self,
        kind: PresetKind,
        undo: bool,
        from: PagePosition,
        cx: &mut Context<Self>,
    ) {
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
        if !matches!(draft.step, Step::Select | Step::Cells(_)) || draft.page_position() != from {
            return;
        }
        if panel.scope(self.wheel_scope.as_ref()) != draft.scope
            || self.wheels.wheels.get(index) != Some(&draft.source)
        {
            self.error = Some("原轮盘或范围已改变，请重新筛选。".into());
            cx.notify();
            return;
        }
        let count = draft.preset_count(kind);
        self.error = None;
        if undo {
            if count == 0 {
                return;
            }
            if let Some(draft) = self.filtered_mut() {
                draft.undo_presets(kind);
                self.status = format!("已撤销 {count} 格{}预选，其他选择保留。", kind.label());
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
                kind,
                &Catalog::new(&self.wheels, self.triggers.bindings()).for_filter(draft.search_site),
                &self.wheel_scenes,
                |action| self.replacement_unavailable(action).is_none(),
            );
            if let Some(panel) = self.wheel_replacements.as_mut() {
                panel.filtered = Some(draft);
            }
            match result {
                Ok(0) if kind == PresetKind::EaClip => {
                self.status = "没有可预选的 EaClip 动作。请检查格名和插件状态，网页链接和文字草稿还需要 Chrome 专属布局和浏览器连接器。".into()
                }
                Ok(0) => {
                    self.status =
                        "没有可预选的内置动作。请检查格名、布局和浏览器连接器，或手动选择。".into()
                }
                Ok(n) => {
                    let note = match kind {
                        PresetKind::Native => "请核对实际操作和搜索站点。",
                        PresetKind::EaClip => "请核对操作和浏览器权限。",
                    };
                    self.status = if count == 0 {
                        format!("已预选 {n} 格{}动作。{note}", kind.label())
                    } else {
                        format!("已补选 {n} 格，{}动作共预选 {} 格。{note}", kind.label(), count+n)
                    };
                }
                Err(reason) => self.error = Some(reason),
            }
        }
        cx.notify();
    }
}
