//! 待确认轮盘方案不注册临时触发器，沿用轮盘直连的保存检查和撤销记录。
use super::*;
use routes::{Change, Picks};

mod cleanup;
mod try_wheel;
pub(crate) use try_wheel::WheelTrial;

#[cfg(test)]
mod tests;

impl Workspace {
    fn current_route_selection(&self, change: &Rc<Change>, picks: &Rc<Picks>) -> bool {
        self.home.route_previous.is_none() && self.current_route_snapshot(change, picks)
    }

    fn current_route_snapshot(&self, change: &Rc<Change>, picks: &Rc<Picks>) -> bool {
        self.home.settings_cleanup.is_none()
            && self.home.wheel_trial.is_none()
            && Rc::ptr_eq(picks, &self.home.route_picks)
            && self
                .active_routes()
                .is_some_and(|current| Rc::ptr_eq(current, change))
    }

    pub(in crate::reflex_home) fn route_options(
        &self,
        change: &Change,
    ) -> (usize, Option<Rc<Picks>>) {
        let extra = change.extras(self.triggers.bindings(), self.excluded_applications.saved());
        (extra.rows.len(), change.quick_picks(extra).map(Rc::new))
    }

    pub(super) fn quick_route_review(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        layout: Option<Option<&str>>,
        cx: &mut Context<Self>,
    ) {
        if self.home.route_previous.is_none() && layout.is_some() {
            return;
        }
        self.update_quick_filter(change, picks, cx, |filter, all| {
            filter.select(change, all, layout)
        });
    }

    pub(super) fn toggle_quick_group(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        label: &str,
        route: routes::Route,
        cx: &mut Context<Self>,
    ) {
        if self.home.route_previous.is_none() {
            return;
        }
        self.update_quick_filter(change, picks, cx, |filter, all| {
            filter.toggle(change, all, label, route)
        });
    }

    pub(super) fn set_quick_note_target(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        from: Verb,
        to: Verb,
        cx: &mut Context<Self>,
    ) {
        if self.home.route_previous.is_none() {
            return;
        }
        self.update_quick_filter(change, picks, cx, |filter, all| {
            filter.set_note_target(change, all, from, to)
        });
    }

    fn update_quick_filter(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut routes::QuickFilter, &Picks) -> bool,
    ) {
        if !self.current_route_snapshot(change, picks)
            || self.test_data
            || self.page != crate::Page::Home
            || self.home.invalid.is_some()
            || (self.home.wheel_batch.is_some() && self.active_local().is_none())
            || self.recording
            || self.legacy_close_requested
        {
            return;
        }
        let Some(all) = self.home.route_quick.as_deref() else {
            return;
        };
        let mut filter = self.home.route_filter.clone();
        if self.home.route_previous.is_none() {
            filter.restore_note_targets(picks);
        }
        if !update(&mut filter, all) {
            return;
        }
        let Some(next) = filter.picked(change, all) else {
            return;
        };
        if self.home.route_previous.is_none() || filter.layout() != self.home.route_filter.layout()
        {
            self.home.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        self.home
            .route_previous
            .get_or_insert_with(|| picks.clone());
        self.home.route_filter = filter;
        self.home.route_picks = Rc::new(next);
        self.home.notice = None;
        cx.notify();
    }

    pub(super) fn leave_quick_routes(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_snapshot(change, picks) {
            return;
        }
        if restore && self.quick_from_local_list() {
            self.reload_home(cx);
            return;
        }
        let Some(previous) = self.home.route_previous.take() else {
            return;
        };
        self.home.route_filter = Default::default();
        // 即使返回了相同的选择，上一页仍在队列里的「保存」「放弃」也不能生效。
        self.home.route_picks = Rc::new(if restore {
            (*previous).clone()
        } else {
            (**picks).clone()
        });
        self.home.notice = None;
        self.home.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    /// 只展开可核对的旧入口，默认不选中任何一格。收回时只清除这部分选择。
    pub(super) fn show_route_extras(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_selection(change, picks) || self.active_local().is_some() {
            return;
        }
        let next = if picks.extra.is_some() {
            None
        } else {
            let extra = change.extras(self.triggers.bindings(), self.excluded_applications.saved());
            if extra.rows.is_empty() {
                self.home.notice = Some("这些布局中没有可另选的旧入口。".into());
                cx.notify();
                return;
            }
            Some(extra)
        };
        let current = Rc::make_mut(&mut self.home.route_picks);
        if next.is_none() {
            current.clear_extra_note_targets();
        }
        current.extra = next;
        self.home.notice = None;
        cx.notify();
    }

    pub(super) fn switch_route_page(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_selection(change, picks)
            || picks
                .extra
                .as_ref()
                .and_then(|e| e.alternate_page)
                .is_none_or(|(i, _)| i != index)
        {
            return;
        }
        if let Some(extra) = &mut Rc::make_mut(&mut self.home.route_picks).extra {
            extra.switch_page(index);
        }
        self.home.notice = None;
        cx.notify();
    }

    /// 另选组只能属于同一用途。桌面网页格和清空都需独立勾选。
    pub(super) fn toggle_route_extras(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        indices: &[usize],
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_selection(change, picks) {
            return;
        }
        let Some(extra) = picks.effective_extras() else {
            return;
        };
        let Some(first) = indices.first().and_then(|&i| extra.rows.get(i)) else {
            return;
        };
        if ((first.route.clears() || first.route == routes::Route::EaClip(Verb::SaveTypedLink))
            && indices.len() != 1)
            || indices
                .iter()
                .any(|&i| extra.rows.get(i).is_none_or(|r| r.route != first.route))
        {
            return;
        }
        let select = indices.iter().any(|i| !extra.selected.contains(i));
        if let Some(extra) = &mut Rc::make_mut(&mut self.home.route_picks).extra {
            for &i in indices {
                if select {
                    extra.selected.insert(i);
                } else {
                    extra.selected.remove(&i);
                }
            }
        }
        self.home.notice = None;
        cx.notify();
    }

    /// 只选当前布局的原方案。保留同布局已明确勾选的补充项，绝不自动补选。
    pub(super) fn select_route_layout(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        row: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = change.rows.get(row) else {
            return;
        };
        if !self.current_route_selection(change, picks) {
            return;
        }
        let next = Rc::make_mut(&mut self.home.route_picks);
        next.skipped = change
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, other)| (other.process != target.process).then_some(i))
            .collect();
        if let Some(extra) = &mut next.extra {
            extra.selected.retain(|&i| {
                extra
                    .rows
                    .get(i)
                    .is_some_and(|r| r.process == target.process)
            });
        }
        self.home.notice = None;
        cx.notify();
    }

    pub(super) fn toggle_routes(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        indices: &[usize],
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_selection(change, picks)
            || indices.is_empty()
            || indices.iter().any(|&i| i >= change.rows.len())
        {
            return;
        }
        let select = indices.iter().any(|i| picks.skipped.contains(i));
        let next = &mut Rc::make_mut(&mut self.home.route_picks).skipped;
        for i in indices {
            if select {
                next.remove(i);
            } else {
                next.insert(*i);
            }
        }
        self.home.notice = None;
        cx.notify();
    }

    /// 只改已勾选的原「复制选区收藏」格。改方式不会勾回用户排除的格子。
    pub(super) fn set_route_mode(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        indices: &[usize],
        mode: Verb,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_selection(change, picks)
            || indices.is_empty()
            || indices.iter().any(|&i| {
                picks.skipped.contains(&i)
                    || change
                        .alternative(i)
                        .is_none_or(|v| mode != v && mode != Verb::CollectCopy)
            })
        {
            return;
        }
        let selected = &mut Rc::make_mut(&mut self.home.route_picks).alternatives;
        for &i in indices {
            if mode != Verb::CollectCopy {
                selected.insert(i, mode);
            } else {
                selected.remove(&i);
            }
        }
        self.home.notice = None;
        cx.notify();
    }

    pub(super) fn check_route_review(&self, change: &Change) -> Result<(), String> {
        self.checked_route_picks(change).map(|_| ())
    }

    fn checked_route_picks(&self, change: &Change) -> Result<Rc<Picks>, String> {
        if self.home.wheel_trial.is_some() {
            return Err("请先结束轮盘试用。".into());
        }
        self.review_route_picks(change, false)
    }

    fn review_route_picks(&self, change: &Change, trial: bool) -> Result<Rc<Picks>, String> {
        if self.test_data || self.legacy_close_requested || self.wheels_error.is_some() {
            return Err("请在可用的日常轮盘中核对这份方案。".into());
        }
        if self.page != crate::Page::Home
            || self.home.invalid.is_some()
            || self.recording
            || (self.home.wheel_batch.is_some() && self.active_local().is_none())
            || self.home.trial.is_some()
            || self.home.job.is_some()
            || self.home.edit.is_some()
        {
            return Err("请先结束当前编辑、录制或试按，再核对方案。".into());
        }
        if !self.wheels.wheels.contains(&change.before) || !self.uses_wheel(&change.before) {
            return Err("当前轮盘或呼出组合已变化，请重新载入。".into());
        }
        if self.active_local().is_some_and(|local| {
            !std::ptr::eq(local.change.as_ref(), change) || !self.local_routes_current(local)
        }) {
            return Err("当前布局或呼出组合已变化，请刷新后重新核对。".into());
        }
        let picks = self.reviewed_picks(change)?;
        let rows = change.effective_rows(&picks);
        let selected = picks.all_selected(&rows);
        if selected.is_empty() {
            return Err("请至少选择一格。".into());
        }
        if selected.len() > 32 {
            return Err("一次最多调整 32 格，请减少勾选。".into());
        }
        // 试用保留原方位。依赖不满足的格子在实际轮盘中单独禁用。
        if trial {
            return Ok(picks);
        }
        for row in selected {
            // 清空的格子只复核原格身份，不要求安装不会写入的替代动作。
            if self
                .home
                .settings_cleanup
                .as_ref()
                .is_some_and(|cleanup| cleanup.clears(row))
            {
                continue;
            }
            if let Some(reason) = row
                .route
                .action()
                .and_then(|action| self.action_unavailable_reason(&action))
            {
                let name = row.route.replacement_label().unwrap_or(&row.label);
                return Err(format!(
                    "{} 的「{name}」不可用。{reason}",
                    routes::layout_name(row.process.as_deref())
                ));
            }
        }
        Ok(picks)
    }

    fn close_route_review(
        &mut self,
        change: &Rc<Change>,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let path = settings::path();
        if !self
            .active_routes()
            .is_some_and(|active| Rc::ptr_eq(change, active))
        {
            return Err("方案已更新，请重新核对。".into());
        }
        let draft = self.home.draft.as_ref();
        if !save {
            if self.home.settings_cleanup.is_some() {
                return Err("请先返回直连核对页。".into());
            }
            if let Some(draft) = draft {
                settings::reflex::discard(&path, Some(draft))?;
            }
            self.reload_home(cx);
            return Ok(());
        }
        let picks = self.checked_route_picks(change)?;
        if self.has_wheel_editor_draft(cx) {
            return Err("请先完成或取消未保存的轮盘编辑。".into());
        }
        let locked = draft
            .map(|draft| draft.lock_routes(&path, self.triggers.bindings()))
            .transpose()?;
        let local_lock = if draft.is_none() {
            Some(settings::reflex::wheel_routes::lock_without_proposal(
                &path,
            )?)
        } else {
            None
        };
        let previous = change.clone();
        // 接续用整批预选，保留在逐格调整或精简前选好的笔记用途。
        let mut filter = routes::QuickFilter::default();
        filter.restore_note_targets(&self.home.route_picks);
        let quick = self
            .home
            .route_quick
            .as_deref()
            .and_then(|all| filter.full(change, all));
        // 原方案负责版本检查。原行与另选行共同复核，一次写入，共用同一条撤销记录。
        let change = change.picked(
            &picks,
            self.triggers.bindings(),
            self.excluded_applications.saved(),
        )?;
        let (after, counts) = if let Some(cleanup) = &self.home.settings_cleanup {
            let after = cleanup.apply(&change)?;
            let cleared = cleanup.cleared_count();
            (
                after,
                (
                    change
                        .rows
                        .len()
                        .checked_sub(cleared)
                        .ok_or("清空数量已变化。")?,
                    0,
                    cleared,
                ),
            )
        } else {
            let counts = change.counts();
            (change.after, counts)
        };
        self.commit_history_change(&change.before, &after, counts, cx)?;
        drop(local_lock);
        let warning = locked.and_then(|guard| guard.finish());
        self.home.route_continue =
            quick.and_then(|picks| self.remaining_routes(&previous, &picks, &after));
        self.reload_home(cx);
        self.home.notice = Some(warning.unwrap_or_else(|| {
            if counts.2 > 0 {
                return format!(
                    "「{}」已调整 {} 格，其中清空 {} 格。呼出组合未变。",
                    change.before.name,
                    change.rows.len(),
                    counts.2
                );
            }
            format!(
                "「{}」已保存 {} 格直连，呼出组合未变。",
                change.before.name,
                change.rows.len()
            )
        }));
        Ok(())
    }

    pub(super) fn finish_route_review(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        save: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_snapshot(change, picks)
            || (!save && self.home.route_previous.is_some())
        {
            return;
        }
        if let Err(reason) = self.close_route_review(change, save, cx) {
            self.home.notice = Some(reason);
        }
        cx.notify();
    }
}
