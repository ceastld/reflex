//! 触发记录只定位现有的候选。继续沿用首页的预选、确认、冲突检查与撤销。
use super::*;
use crate::{hit_history::WheelCell, Page};
use routes::{Picks, QuickFilter};

struct Focus {
    local: Option<Rc<Local>>,
    filter: QuickFilter,
    picks: Picks,
}

impl Workspace {
    fn history_focus(&self, cell: &WheelCell) -> Option<Focus> {
        if self.test_data
            || self.wheels_error.is_some()
            || self.home.invalid.is_some()
            || self.home.wheel_batch.is_some()
            || self.home.route_previous.is_some()
            || self.home.settings_cleanup.is_some()
            || self.home.edit.is_some()
            || self.home.job.is_some()
            || self.home.trial.is_some()
        {
            return None;
        }
        let (wheel, process, slot) = cell.current(self)?;
        let focus = |change: &routes::Change, all: &Picks, local: Option<Rc<Local>>| {
            if change.before != *wheel {
                return None;
            }
            let mut filter = QuickFilter::focus_cell(change, all, process, slot)?;
            if local.is_none() {
                // 从逐格调整切到记录后，预选仍应沿用用户改过的笔记用途。
                filter.restore_note_targets(&self.home.route_picks);
            }
            let picks = filter.picked(change, all)?;
            Some(Focus {
                local,
                filter,
                picks,
            })
        };
        if let Some(draft) = &self.home.draft {
            // 不绕过已有提案，也不能用同名本机批次替代尚未确认的提案。
            return focus(
                draft.routes.as_deref()?,
                self.home.route_quick.as_deref()?,
                None,
            );
        }
        self.home
            .route_continue
            .iter()
            .chain(&self.home.local_routes)
            .find_map(|entry| focus(&entry.change, &entry.quick, Some(entry.clone())))
    }

    pub(crate) fn can_review_hit_cell(&self, cell: &WheelCell) -> bool {
        !self.legacy_close_requested && !self.recording && self.history_focus(cell).is_some()
    }

    pub(crate) fn review_hit_cell(&mut self, cell: &Rc<WheelCell>, cx: &mut Context<Self>) {
        if self.page != Page::History
            || self.mode.history_only()
            || !self
                .hits
                .iter()
                .any(|h| h.cell.as_ref().is_some_and(|c| Rc::ptr_eq(c, cell)))
            || !self.can_review_hit_cell(cell)
        {
            return;
        }
        if self.has_wheel_editor_draft(cx) || !self.home.input.read(cx).text_ref().is_empty() {
            self.error =
                Some("请先处理未完成的轮盘编辑或「我的操作」中的输入，再核对本格。".into());
            cx.notify();
            return;
        }
        // 打开首页会从磁盘刷新待确认方案。只允许进入仍然匹配的那一格。
        self.open_page(Page::Home, cx);
        let Some(focus) = self.history_focus(cell) else {
            self.home.notice = Some("可直连的原格或方案已变化，请重新核对。".into());
            return;
        };
        if let Some(local) = focus.local {
            self.open_local_routes(&local, cx);
            if self.active_local().is_none() {
                return;
            }
        } else {
            self.home.route_previous = Some(self.home.route_picks.clone());
        }
        self.home.route_filter = focus.filter;
        self.home.route_picks = Rc::new(focus.picks);
        self.home.notice = Some("已定位到触发记录中的原格，只勾选了这一格。".into());
        cx.notify();
    }
}
