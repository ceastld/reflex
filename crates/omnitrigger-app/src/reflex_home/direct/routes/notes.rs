//! 同一布局最多有一个可核对的云笔记格。用途单独保存，原行和补选白名单不变。
use super::*;

#[cfg(test)]
mod tests;

pub(super) type Targets = BTreeMap<Option<String>, Target>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    wheel: String,
    extra: bool,
    original: Row,
    projected: Row,
    source: ActionSpec,
}

fn note(verb: Verb) -> bool {
    matches!(
        verb,
        Verb::OpenFavorites | Verb::SearchFavorites | Verb::NewNote
    )
}

impl Target {
    fn valid(&self, change: &Change, picks: &Picks) -> bool {
        let row = &self.original;
        let Route::EaClip(verb) = self.projected.route else {
            return false;
        };
        let member = if self.extra {
            row.route == Route::EaClip(Verb::OpenFavorites)
                && change.extra_position(row)
                && picks
                    .extra
                    .as_ref()
                    .is_some_and(|extra| extra.rows.contains(row))
        } else {
            change.rows.contains(row)
        };
        member
            && self.wheel == change.before.id
            && row.label == "云笔记"
            && matches!(row.route, Route::EaClip(from) if note(from) && from != verb)
            && note(verb)
            && self.projected
                == (Row {
                    route: Route::EaClip(verb),
                    ..row.clone()
                })
            && row.quick_replacement(&change.before) == Some((&self.source, row.route))
            && self.projected.quick_replacement(&change.before)
                == Some((&self.source, self.projected.route))
    }
}

impl Picks {
    pub(super) fn valid_notes(&self, change: &Change) -> bool {
        self.notes.iter().all(|(process, target)| {
            process == &target.original.process && target.valid(change, self)
        })
    }

    pub(super) fn note_row<'a>(&'a self, row: &'a Row) -> &'a Row {
        self.notes
            .get(&row.process)
            .filter(|target| target.original == *row)
            .map_or(row, |target| &target.projected)
    }

    pub(in crate::reflex_home) fn effective_extras(&self) -> Option<Extras> {
        let mut extra = self.extra.clone()?;
        for row in &mut extra.rows {
            row.route = self.note_row(row).route;
        }
        Some(extra)
    }

    pub(in crate::reflex_home) fn clear_extra_note_targets(&mut self) {
        self.notes.retain(|_, target| !target.extra);
    }

    pub(super) fn plan_notes(
        &self,
        original: &Change,
        raw: Change,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Result<Change, String> {
        let stale = "云笔记原格或所选用途已变化，请重新核对。";
        if !self.valid_notes(original) {
            return Err(stale.into());
        }
        if !raw.rows.iter().any(|row| self.note_row(row) != row) {
            return Ok(raw);
        }
        // 用同一份实际候选复核隐藏同名、别名引用、应用范围和位置，不接受任意插件动作。
        let entries: Vec<_> = raw
            .rows
            .iter()
            .map(|row| self.note_row(row).entry(&raw.before.id))
            .collect();
        let selected = plan(&raw.before, bindings, excluded, &entries)?;
        if selected
            .rows
            .iter()
            .ne(raw.rows.iter().map(|row| self.note_row(row)))
        {
            return Err(stale.into());
        }
        Ok(selected)
    }
}

impl QuickFilter {
    pub(in crate::reflex_home) fn restore_note_targets(&mut self, picks: &Picks) {
        self.notes.clone_from(&picks.notes);
    }

    /// 用于接续。保留其他布局及暂缓格的用途，不改变完整预选中的格子范围。
    pub(in crate::reflex_home) fn full(&self, change: &Change, all: &Picks) -> Option<Picks> {
        if all.raw_selected(&change.rows).is_empty() {
            return None;
        }
        let mut full = all.clone();
        full.notes.clone_from(&self.notes);
        full.valid_notes(change).then_some(full)
    }

    pub(in crate::reflex_home) fn can_set_note_target(
        &self,
        change: &Change,
        all: &Picks,
        from: Verb,
        to: Verb,
    ) -> bool {
        self.clone().set_note_target(change, all, from, to)
    }

    pub(in crate::reflex_home) fn set_note_target(
        &mut self,
        change: &Change,
        all: &Picks,
        from: Verb,
        to: Verb,
    ) -> bool {
        if from == to || !note(from) || !note(to) {
            return false;
        }
        let Some(picks) = self.picked(change, all) else {
            return false;
        };
        let mut next = self.notes.clone();
        for row in picks.raw_selected(&change.rows) {
            if row.label != "云笔记" || picks.note_row(row).route != Route::EaClip(from) {
                continue;
            }
            if row.route == Route::EaClip(to) {
                next.remove(&row.process);
                continue;
            }
            let Some((source, _)) = row.quick_replacement(&change.before) else {
                return false;
            };
            let target = Target {
                wheel: change.before.id.clone(),
                extra: !change.rows.contains(row),
                original: row.clone(),
                projected: Row {
                    route: Route::EaClip(to),
                    ..row.clone()
                },
                source: source.clone(),
            };
            if !target.valid(change, &picks) {
                return false;
            }
            next.insert(row.process.clone(), target);
        }
        if next == self.notes {
            return false;
        }
        self.notes = next;
        true
    }
}
