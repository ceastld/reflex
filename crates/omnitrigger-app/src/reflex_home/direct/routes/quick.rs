//! 预选只改变核对页里的临时勾选。保存时仍经 picked 重建并复核原方案与补充项。
use super::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Deferred {
    Original(usize),
    Extra(usize),
}

/// 布局只决定当前可见范围。暂缓的格子始终按原预选中的行号记录。
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(in crate::reflex_home) struct QuickFilter {
    layout: Option<Option<String>>,
    deferred: BTreeSet<Deferred>,
    pub(super) notes: notes::Targets,
}

impl QuickFilter {
    pub(in crate::reflex_home) fn layout(&self) -> Option<Option<&str>> {
        self.layout.as_ref().map(Option::as_deref)
    }

    pub(in crate::reflex_home) fn scoped(&self, change: &Change, all: &Picks) -> Option<Picks> {
        let full = self.full(change, all)?;
        match self.layout() {
            Some(process) => change.quick_layout(&full, process),
            None => Some(full),
        }
    }

    pub(in crate::reflex_home) fn picked(&self, change: &Change, all: &Picks) -> Option<Picks> {
        let mut picks = self.scoped(change, all)?;
        for &key in &self.deferred {
            match key {
                Deferred::Original(i) => {
                    picks.skipped.insert(i);
                }
                Deferred::Extra(i) => {
                    if let Some(extra) = &mut picks.extra {
                        extra.selected.remove(&i);
                    }
                }
            }
        }
        Some(picks)
    }

    pub(in crate::reflex_home) fn select(
        &mut self,
        change: &Change,
        all: &Picks,
        layout: Option<Option<&str>>,
    ) -> bool {
        let valid = all
            .all_selected(&change.rows)
            .iter()
            .any(|row| layout.is_none_or(|process| row.process.as_deref() == process));
        if valid {
            self.layout = layout.map(|p| p.map(str::to_owned));
        }
        valid
    }

    pub(in crate::reflex_home) fn toggle(
        &mut self,
        change: &Change,
        all: &Picks,
        label: &str,
        route: Route,
    ) -> bool {
        let Some(scope) = self.scoped(change, all) else {
            return false;
        };
        if route.clears() || route == Route::EaClip(Verb::CollectCopy) {
            return false;
        }
        let matches = |row: &Row| !row.added && row.label == label && row.route == route;
        let mut group = BTreeSet::new();
        for (i, row) in change.effective_rows(&scope).iter().enumerate() {
            if !scope.skipped.contains(&i) && matches(row) {
                group.insert(Deferred::Original(i));
            }
        }
        if let Some(extra) = &scope.extra {
            for &i in &extra.selected {
                if extra
                    .rows
                    .get(i)
                    .is_some_and(|row| matches(scope.note_row(row)))
                {
                    group.insert(Deferred::Extra(i));
                }
            }
        }
        if group.is_empty() {
            return false;
        }
        if self.deferred.is_disjoint(&group) {
            self.deferred.extend(group);
        } else {
            self.deferred.retain(|key| !group.contains(key));
        }
        true
    }
}

impl Change {
    pub(in crate::reflex_home) fn quick_picks(&self, mut extra: Extras) -> Option<Picks> {
        let mut picks = Picks::default();
        for (i, row) in self.rows.iter().enumerate() {
            if row.route == Route::EaClip(Verb::CollectCopy) {
                if let Some(verb) = self.alternative(i) {
                    picks.alternatives.insert(i, verb);
                } else {
                    picks.skipped.insert(i);
                }
            } else if row.quick_replacement(&self.before).is_none() {
                picks.skipped.insert(i);
            }
        }
        extra.selected.clear();
        for (i, row) in extra.rows.iter().enumerate() {
            if matches!(
                row.route,
                Route::EditWheel | Route::EaClip(Verb::OpenFavorites | Verb::SaveTypedLink)
            ) && self.extra_position(row)
                && row.quick_replacement(&self.before).is_some()
            {
                extra.selected.insert(i);
            }
        }
        if !extra.selected.is_empty() {
            picks.extra = Some(extra);
        }
        (1..=MAX_BATCH)
            .contains(&picks.all_selected(&self.rows).len())
            .then_some(picks)
    }

    pub(in crate::reflex_home) fn quick_layout(
        &self,
        all: &Picks,
        process: Option<&str>,
    ) -> Option<Picks> {
        let mut picks = all.clone();
        // 保留其他布局的免复制方式，手动勾回时仍按原来预览的方式处理。
        for (i, row) in self.rows.iter().enumerate() {
            if row.process.as_deref() != process {
                picks.skipped.insert(i);
            }
        }
        if let Some(extra) = &mut picks.extra {
            extra.selected.retain(|&i| {
                extra
                    .rows
                    .get(i)
                    .is_some_and(|row| row.process.as_deref() == process)
            });
        }
        (!picks.all_selected(&self.rows).is_empty()).then_some(picks)
    }
}
