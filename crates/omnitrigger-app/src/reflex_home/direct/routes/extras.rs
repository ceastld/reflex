use super::*;
use crate::reflex_home::direct::history_sources;

#[cfg(test)]
#[path = "tests/extras/history.rs"]
mod history_tests;

impl Extras {
    /// 同一格只展示一种处理方式。切换后需重新勾选，不能沿用另一种操作的同意。
    pub(in crate::reflex_home::direct) fn switch_page(&mut self, index: usize) {
        let Some((i, other)) = &mut self.alternate_page else {
            return;
        };
        if *i == index {
            std::mem::swap(&mut self.rows[index].route, other);
            self.selected.remove(&index);
        }
    }

    fn matches_current(&self, mut expected: Self) -> bool {
        if self.alternate_page != expected.alternate_page {
            if let Some((index, _)) = expected.alternate_page {
                expected.switch_page(index);
            }
        }
        self.rows == expected.rows && self.alternate_page == expected.alternate_page
    }
}

impl Change {
    pub(super) fn extra_position(&self, row: &Row) -> bool {
        self.rows.iter().any(|old| old.process == row.process)
            && !self.rows.iter().any(|old| {
                old.process == row.process
                    && old.position.ring == row.position.ring
                    && old.position.sector == row.position.sector
            })
    }

    pub(in crate::reflex_home::direct) fn extras(
        &self,
        bindings: &[settings::Binding],
        excluded: &ExcludedApplications,
    ) -> Extras {
        let mut seen = HashSet::new();
        let mut clear_page = None;
        // 剪贴板已在 Plan::independent 核对编号。补选文件菜单也须排除其他用途复用编号。
        let menu = history_sources::history(&self.before, Verb::FileMenu);
        let rows: Vec<_> = candidates(&self.before, bindings, excluded)
            .into_iter()
            .filter(|candidate| {
                let row = &candidate.row;
                if !self.extra_position(row) {
                    return false;
                }
                match row.route {
                    // 不补空位，也不把动作包或手填命令作为旧 Quicker 格。
                    Route::EaClip(verb @ (Verb::FileMenu | Verb::ClipToggle)) => row
                        .quick_replacement(&self.before)
                        .is_some_and(|(source, _)| {
                            verb == Verb::ClipToggle || menu == Some(source)
                        }),
                    Route::EditWheel
                    | Route::EaClip(Verb::OpenFavorites | Verb::SaveTypedLink)
                    | Route::ClearDesktopPage
                    | Route::ClearDisabledHide => true,
                    _ => false,
                }
            })
            .filter(|candidate| {
                let row = &candidate.row;
                if row.route == Route::ClearDesktopPage {
                    clear_page = Some(row.position);
                }
                seen.insert((candidate.layout, row.position.ring, row.position.sector))
            })
            .map(|candidate| candidate.row)
            .collect();
        // 网页收藏的替换在清空之前列出。只有两种操作都可用时才提供切换。
        let alternate_page = rows
            .iter()
            .position(|row| {
                row.route == Route::EaClip(Verb::SaveTypedLink) && Some(row.position) == clear_page
            })
            .map(|i| (i, Route::ClearDesktopPage));
        Extras {
            rows,
            selected: BTreeSet::new(),
            alternate_page,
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
        if self.rows.len() - picks.skipped.len() + extra.map_or(0, |e| e.selected.len()) > MAX_BATCH
        {
            return Err("一次最多保存 32 个轮盘格，请减少勾选。".into());
        }
        let Some(extra) = extra else {
            return self.subset(&picks.skipped, bindings, excluded);
        };
        if extra
            .selected
            .last()
            .is_some_and(|&i| i >= extra.rows.len())
            || !extra.matches_current(self.extras(bindings, excluded))
        {
            return Err(stale.into());
        }
        // 先复核原白名单与补选来源，再由 plan_notes 复核用户在快选中改过的用途。
        let selected = picks.raw_selected(&self.rows);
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
