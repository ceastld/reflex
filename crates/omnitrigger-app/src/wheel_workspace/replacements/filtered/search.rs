//! 站点属于本次副本的内置搜索预选。手选的候选始终保留完整动作及来源。
use super::*;

fn search_preset(pick: &Pick) -> bool {
    matches!(pick, Pick::Preset(PresetKind::Native, choice)
        if matches!(&choice.action, ActionSpec::Selection(action) if SearchSite::of(action).is_some()))
}

impl Draft {
    pub(super) fn search_preset_count(&self) -> usize {
        self.selection()
            .iter()
            .flat_map(Row::decisions)
            .filter(|row| search_preset(&row.pick))
            .map(|row| row.group.count)
            .sum()
    }

    pub(super) fn set_search_site(
        &mut self,
        site: SearchSite,
        wheels: &Wheels,
        bindings: &[Binding],
    ) -> Result<(), String> {
        if !matches!(self.step, Step::Select) || !wheels.wheels.contains(&self.source) {
            return Err("请在原轮盘的筛选首页选择搜索站点。".into());
        }
        self.verify_groups()?;
        let old_catalog = Catalog::new(wheels, bindings).for_filter(self.search_site);
        let new_catalog = Catalog::new(wheels, bindings).for_filter(site);
        let mut previous = preselect::PresetChoices::new(&old_catalog);
        let mut next = preselect::PresetChoices::new(&new_catalog);
        // 同名的完整动作可能来自不同轮盘或绑定。先复核所有来源，不能只改候选中的 URL。
        let mut updates = Vec::new();
        for row in &mut self.rows {
            let parts = match row {
                Row {
                    pick: Pick::Individual(parts),
                    ..
                } => parts.as_mut_slice(),
                single => std::slice::from_mut(single),
            };
            for part in parts {
                if !search_preset(&part.pick) {
                    continue;
                }
                if previous.get(PresetKind::Native, &part.group).as_deref()
                    != part.pick.replacement()
                {
                    return Err("原来的搜索候选已变化，请重新筛选。".into());
                }
                let choice = next
                    .get(PresetKind::Native, &part.group)
                    .ok_or("当前格子没有对应的搜索候选，请重新筛选。")?;
                updates.push((&mut part.pick, choice));
            }
        }
        for (pick, choice) in updates {
            *pick = Pick::Preset(PresetKind::Native, choice);
        }
        self.search_site = site;
        self.refresh_quick();
        Ok(())
    }
}

impl Workspace {
    fn change_filter_site(
        &mut self,
        from: PagePosition,
        current: SearchSite,
        site: SearchSite,
        cx: &mut Context<Self>,
    ) {
        if self.page != crate::Page::Wheels
            || self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
        {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &mut self.wheel_replacements else {
            return;
        };
        let scope = panel.scope(self.wheel_scope.as_ref());
        let Some(draft) = &mut panel.filtered else {
            return;
        };
        if draft.page_position() != from
            || draft.search_site != current
            || !matches!(draft.step, Step::Select)
        {
            return;
        }
        if draft.scope != scope || self.wheels.wheels.get(index) != Some(&draft.source) {
            self.error = Some("原轮盘或范围已变化，请重新筛选。".into());
        } else {
            self.error = draft
                .set_search_site(site, &self.wheels, self.triggers.bindings())
                .err();
            if self.error.is_none() {
                self.status = format!("本次内置搜索预选使用 {}，手选动作不变。", site.host());
            }
        }
        cx.notify();
    }

    pub(super) fn filtered_search_sites(
        &self,
        draft: &Draft,
        ready: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let picked = draft.search_preset_count();
        let current = draft.search_site;
        if picked + ready == 0 {
            return None;
        }
        if !matches!(draft.step, Step::Select) {
            let note = if matches!(draft.step, Step::Cells(_)) {
                format!("搜索预选使用 {}，返回筛选首页可更改。", current.host())
            } else {
                format!(
                    "内置搜索预选 {picked} 格 · 选中文字将发往 {}",
                    current.host()
                )
            };
            return Some(caption(note).w_full());
        }
        let from = draft.page_position();
        let note = if picked == 0 {
            "内置搜索站点 · 点预选后用于搜索选中文字。".to_owned()
        } else {
            format!(
                "选中文字将发往所选站点。影响各页已预选的 {picked} 格搜索和后续补选，手选不变。"
            )
        };
        Some(
            stack()
                .gap(px(5.))
                .child(caption(note).w_full())
                .child(Self::search_site_tabs(
                    "filter-search-site",
                    Some(current),
                    cx,
                    move |this, site, cx| this.change_filter_site(from, current, site, cx),
                )),
        )
    }
}
