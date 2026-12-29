use super::*;

impl Change {
    pub(in crate::reflex_home::direct) fn extras(
        &self,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Extras {
        let layouts: HashSet<_> = self.rows.iter().map(|row| row.process.as_deref()).collect();
        let mut seen = HashSet::new();
        let rows = candidates(&self.before, bindings, excluded)
            .into_iter()
            .filter(|candidate| {
                let row = &candidate.row;
                matches!(
                    row.route,
                    Route::EditWheel
                        | Route::EaClip(Verb::OpenFavorites)
                        | Route::ClearDesktopPage
                        | Route::ClearDisabledHide
                ) && layouts.contains(&row.process.as_deref())
                    && !self.rows.iter().any(|old| {
                        old.process == row.process
                            && old.position.ring == row.position.ring
                            && old.position.sector == row.position.sector
                    })
                    && seen.insert((candidate.layout, row.position.ring, row.position.sector))
            })
            .map(|candidate| candidate.row)
            .collect();
        Extras {
            rows,
            selected: BTreeSet::new(),
        }
    }

    pub(super) fn plan_picks(
        &self,
        picks: &Picks,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Result<Change, String> {
        let stale = "轮盘入口已变化，请重新核对。";
        let extra = picks.extra.as_ref().filter(|e| !e.selected.is_empty());
        if picks.skipped.last().is_some_and(|&i| i >= self.rows.len()) {
            return Err(stale.into());
        }
        if self.rows.len() - picks.skipped.len() + extra.map_or(0, |e| e.selected.len()) > 32 {
            return Err("一次最多保存 32 个轮盘格，请减少勾选。".into());
        }
        let Some(extra) = extra else {
            return self.subset(&picks.skipped, bindings, excluded);
        };
        if extra
            .selected
            .last()
            .is_some_and(|&i| i >= extra.rows.len())
            || self.extras(bindings, excluded).rows != extra.rows
        {
            return Err(stale.into());
        }
        let selected = picks.all_selected(&self.rows);
        let entries: Vec<_> = selected
            .iter()
            .map(|row| row.entry(&self.before.id))
            .collect();
        let change = plan(&self.before, bindings, excluded, &entries)?;
        // plan 已排除重复方位并按候选顺序生成。逐行核对名称和操作，不假设额外行排在最后。
        if change.rows.len() != selected.len()
            || selected.iter().any(|row| !change.rows.contains(row))
        {
            return Err(stale.into());
        }
        Ok(change)
    }
}
