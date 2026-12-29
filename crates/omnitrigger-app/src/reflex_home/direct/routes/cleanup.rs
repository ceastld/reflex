//! 仅在已勾的直连格上另行确认清空，不向命令行增加删除权限。
use super::*;

#[cfg(test)]
mod tests;

const STALE: &str = "设置菜单或直连选择已变化，请返回重新核对。";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::reflex_home) struct SettingsCleanup {
    pub(in crate::reflex_home::direct) targets: Vec<Row>,
    pub(in crate::reflex_home::direct) selected: BTreeSet<usize>,
    pub(in crate::reflex_home::direct) also_replace: bool,
    pub(in crate::reflex_home::direct) others: usize,
    wheel_id: String,
    // 原行和补选合并后可能重排。记录实际呈现的目标以及完整旧调用，不依赖合并后的序号。
    sources: Vec<(Row, ActionSpec)>,
}

impl SettingsCleanup {
    pub(in crate::reflex_home) fn new(change: &Change, picks: &Picks) -> Option<Self> {
        if !picks.valid_notes(change)
            || picks
                .skipped
                .last()
                .is_some_and(|&i| i >= change.rows.len())
            || picks
                .alternatives
                .iter()
                .any(|(&i, &verb)| change.alternative(i) != Some(verb))
            || picks.extra.as_ref().is_some_and(|extra| {
                extra.selected.iter().any(|&i| {
                    extra.rows.get(i).is_none_or(|row| {
                        !change.extra_position(row)
                            || !matches!(
                                row.route,
                                Route::EditWheel
                                    | Route::EaClip(Verb::OpenFavorites | Verb::SaveTypedLink)
                            )
                    })
                })
            })
        {
            return None;
        }
        let selected = picks.all_selected(&change.rows);
        if selected.len() > MAX_BATCH {
            return None;
        }
        let mut targets = Vec::new();
        let mut sources = Vec::new();
        let mut positions = HashSet::new();
        let effective = change.effective_rows(picks);
        for (raw, row) in selected.into_iter().zip(picks.all_selected(&effective)) {
            let (source, target) = raw.quick_replacement(&change.before)?;
            if row.route != target
                || (row.label == "设置菜单") != (target == Route::EditWheel)
                || !positions.insert((
                    row.process.as_deref(),
                    row.position.ring,
                    row.position.sector,
                ))
            {
                return None;
            }
            if target == Route::EditWheel {
                let slots = match row.process.as_deref() {
                    None => &change.before.slots,
                    Some(p) => &change.before.override_for_process(Some(p))?.slots,
                };
                if slots.iter().filter(|slot| slot.scene.is_none()).count() < 2 {
                    continue;
                }
                targets.push(row.clone());
            }
            sources.push((row.clone(), source.clone()));
        }
        (!targets.is_empty()).then(|| Self {
            others: sources.len() - targets.len(),
            targets,
            selected: BTreeSet::new(),
            also_replace: false,
            wheel_id: change.before.id.clone(),
            sources,
        })
    }

    fn check_selection(&self) -> Result<(), String> {
        let Some(&last) = self.selected.last() else {
            return Err("请至少勾选一个要清空的设置菜单。".into());
        };
        if last >= self.targets.len() {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn includes(&self, row: &Row) -> bool {
        if row.route == Route::EditWheel {
            self.selected
                .iter()
                .any(|&i| self.targets.get(i) == Some(row))
        } else {
            self.also_replace
        }
    }

    pub(in crate::reflex_home) fn picks(
        &self,
        change: &Change,
        original: &Picks,
    ) -> Result<Picks, String> {
        self.check_selection()?;
        let mut current = Self::new(change, original).ok_or(STALE)?;
        current.selected.clone_from(&self.selected);
        current.also_replace = self.also_replace;
        if current != *self {
            return Err(STALE.into());
        }
        let mut picks = original.clone();
        for (i, row) in change.rows.iter().enumerate() {
            if !self.includes(row) {
                picks.skipped.insert(i);
            }
        }
        if let Some(extra) = &mut picks.extra {
            extra.selected.retain(|&i| self.includes(&extra.rows[i]));
        }
        Ok(picks)
    }

    pub(in crate::reflex_home) fn apply(
        &self,
        verified: &Change,
    ) -> Result<WheelDefinition, String> {
        self.check_selection()?;
        let total = self.selected.len() + if self.also_replace { self.others } else { 0 };
        if self.wheel_id != verified.before.id || verified.rows.len() != total {
            return Err(STALE.into());
        }
        let mut after = verified.before.clone();
        let mut remove = Vec::new();
        // 只有原位替换可以进入这里。先对照刚才核验的整盘，确认未涉及的格子完全不变。
        for (row, original) in &self.sources {
            if !self.includes(row) {
                continue;
            }
            if !verified.rows.contains(row)
                || row.quick_replacement(&verified.before) != Some((original, row.route))
            {
                return Err(STALE.into());
            }
            let layout = match &row.process {
                None => 0,
                Some(p) => {
                    after
                        .app_overrides
                        .iter()
                        .position(|app| app.process == *p)
                        .ok_or(STALE)?
                        + 1
                }
            };
            let slots = layout_slots(&mut after, layout);
            let index = slots
                .iter()
                .position(|slot| slot.scene.is_none() && slot.position == Some(row.position))
                .ok_or(STALE)?;
            let slot = &mut slots[index];
            slot.action = row.route.action().ok_or(STALE)?;
            if let Some(label) = row.route.replacement_label() {
                slot.label = label.into();
            }
            if row.route == Route::EditWheel {
                remove.push((layout, index));
            }
        }
        if after != verified.after || remove.len() != self.selected.len() {
            return Err(STALE.into());
        }
        remove.sort_unstable();
        for (layout, index) in remove.into_iter().rev() {
            let slots = layout_slots(&mut after, layout);
            if slots.iter().filter(|slot| slot.scene.is_none()).count() < 2 {
                return Err("每个布局至少要保留一个普通格。".into());
            }
            slots.remove(index);
        }
        after.validate()?;
        Ok(after)
    }
}

fn layout_slots(wheel: &mut WheelDefinition, layout: usize) -> &mut Vec<WheelSlot> {
    match layout {
        0 => &mut wheel.slots,
        n => &mut wheel.app_overrides[n - 1].slots,
    }
}
