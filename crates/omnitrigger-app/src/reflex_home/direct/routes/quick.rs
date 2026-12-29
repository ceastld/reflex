//! 预选只改变核对页里的临时勾选。保存时仍经 picked 重建并复核原方案与补充项。
use super::*;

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
