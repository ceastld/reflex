//! 待确认轮盘方案不注册临时触发器，沿用轮盘直连的保存检查和撤销记录。
use super::*;
use routes::Change;

#[cfg(test)]
mod tests;

impl Workspace {
    pub(super) fn check_route_review(&self, change: &Change) -> Result<(), String> {
        if self.test_data || self.legacy_close_requested || self.wheels_error.is_some() {
            return Err("请在可用的日常轮盘中核对这份方案。".into());
        }
        if self.page != crate::Page::Home
            || self.home.invalid.is_some()
            || self.recording
            || self.home.wheel_batch.is_some()
            || self.home.trial.is_some()
            || self.home.job.is_some()
            || self.home.edit.is_some()
        {
            return Err("请先结束当前编辑、录制或试按，再核对方案。".into());
        }
        if !self.wheels.wheels.contains(&change.before) || !self.uses_wheel(&change.before) {
            return Err("当前轮盘或呼出组合已变化，请重新载入。".into());
        }
        for row in &change.rows {
            if let Some(reason) = row
                .route
                .action()
                .and_then(|action| self.action_unavailable_reason(&action))
            {
                return Err(format!("「{}」不可用。{reason}", row.label));
            }
        }
        Ok(())
    }

    fn close_route_review(
        &mut self,
        change: &Rc<Change>,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let path = settings::path();
        let draft = self
            .home
            .draft
            .as_ref()
            .filter(|draft| {
                draft
                    .routes
                    .as_ref()
                    .is_some_and(|current| Rc::ptr_eq(current, change))
            })
            .ok_or("方案已更新，请重新核对。")?;
        if !save {
            settings::reflex::discard(&path, Some(draft))?;
            self.reload_home(cx);
            return Ok(());
        }
        self.check_route_review(change)?;
        if self.has_wheel_draft(cx) {
            return Err("请先完成或取消未保存的轮盘编辑。".into());
        }
        let locked = draft.lock_routes(&path, self.triggers.bindings())?;
        let counts = change.counts();
        self.commit_history_change(&change.before, &change.after, counts, cx)?;
        let warning = locked.finish();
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
        save: bool,
        cx: &mut Context<Self>,
    ) {
        if let Err(reason) = self.close_route_review(change, save, cx) {
            self.home.notice = Some(reason);
        }
        cx.notify();
    }
}
