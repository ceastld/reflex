//! 仅借用原轮盘一次。没有临时绑定，也不持有保存或移除待确认方案的权限。
use super::*;

pub(crate) struct WheelTrial {
    pub(crate) plan: routes::Trial,
    change: Rc<Change>,
    picks: Rc<Picks>,
}

const STALE: &str = "原轮盘、触发器或待确认方案已变化，请刷新后重新试用。";

impl Workspace {
    // 同时核对内存中的待确认方案与磁盘上的原件。没有提案时也必须确认仍然没有。
    fn wheel_trial_plan(
        &self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
    ) -> Result<routes::Trial, String> {
        if self.home.route_previous.is_none()
            || self.home.settings_cleanup.is_some()
            || !self
                .active_routes()
                .is_some_and(|current| Rc::ptr_eq(current, change))
            || !Rc::ptr_eq(picks, &self.home.route_picks)
            || self
                .home
                .route_quick
                .as_deref()
                .and_then(|all| self.home.route_filter.picked(change, all))
                .as_ref()
                != Some(picks.as_ref())
        {
            return Err(STALE.into());
        }
        if !self.ready || !self.listen || self.restarting || self.paused {
            return Err("请先恢复输入监听，再试用直连。".into());
        }
        self.review_route_picks(change, true)?;
        let path = settings::path();
        let live = self.triggers.bindings();
        let excluded = self.excluded_applications.saved();
        let config = settings::load_trigger_configuration(&path, true).map_err(|_| STALE)?;
        if !settings::same_bindings(&config.bindings, live)
            || &config.excluded_applications != excluded
            || config.scenes != self.wheel_scenes
            || !crate::wheels::Wheels::load(&path)
                .map_err(|_| STALE)?
                .wheels
                .contains(&change.before)
        {
            return Err(STALE.into());
        }
        match (
            &self.home.draft,
            settings::reflex::pending(&path, false).map_err(|_| STALE)?,
        ) {
            (None, None) if self.active_local().is_some() => {}
            (Some(old), Some(now)) if old.same_route_proposal(&now) => now.verify(live)?,
            _ => return Err(STALE.into()),
        }
        routes::Trial::new(change, picks, live, excluded)
    }

    pub(in crate::reflex_home::direct) fn arm_wheel_trial(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_snapshot(change, picks) || self.home.route_previous.is_none() {
            return;
        }
        if self.wheel_active.is_some() || self.has_wheel_editor_draft(cx) {
            self.home.notice = Some("请先关闭当前轮盘或完成未保存的轮盘编辑。".into());
            cx.notify();
            return;
        }
        match self.wheel_trial_plan(change, picks) {
            Err(reason) => self.home.notice = Some(reason),
            Ok(plan) => {
                // 切换面板时更换选择快照，使试用前排队的保存、返回等回调失效。
                self.home.route_picks = Rc::new((**picks).clone());
                self.home.wheel_trial = Some(Rc::new(WheelTrial {
                    plan,
                    change: change.clone(),
                    picks: self.home.route_picks.clone(),
                }));
                self.home.notice = None;
                self.home.scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
        }
        cx.notify();
    }

    pub(crate) fn trial_is_current(&self, ticket: &Rc<WheelTrial>) -> bool {
        self.home
            .wheel_trial
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(ticket, current))
            && Rc::ptr_eq(&self.home.route_picks, &ticket.picks)
            && self
                .active_routes()
                .is_some_and(|change| Rc::ptr_eq(&ticket.change, change))
            && self.home.route_previous.is_some()
            && self.home.settings_cleanup.is_none()
            && !self.legacy_close_requested
            && !self.test_data
            && self.page == crate::Page::Home
            && self.ready
            && self.listen
            && !self.restarting
            && !self.paused
            && !self.recording
    }

    pub(crate) fn verify_wheel_trial(&self, ticket: &Rc<WheelTrial>) -> bool {
        self.trial_is_current(ticket)
            && self
                .wheel_trial_plan(&ticket.change, &ticket.picks)
                .is_ok_and(|plan| plan == ticket.plan)
    }

    pub(crate) fn clear_wheel_trial(&mut self) {
        if self.home.wheel_trial.take().is_some() {
            self.home.route_picks = Rc::new((*self.home.route_picks).clone());
            self.home.notice = Some("试用已结束，原轮盘未改动。".into());
        }
    }

    pub(crate) fn stop_wheel_trial(&mut self, cx: &mut Context<Self>) {
        let active = self
            .active_wheel
            .as_ref()
            .is_some_and(crate::wheel_workspace::ActiveWheel::is_trial);
        if self.home.wheel_trial.is_some() || active {
            self.clear_wheel_trial();
            if active {
                self.hide_wheel(cx);
            }
            cx.notify();
        }
    }

    pub(in crate::reflex_home::direct) fn cancel_wheel_trial(
        &mut self,
        ticket: &Rc<WheelTrial>,
        cx: &mut Context<Self>,
    ) {
        if self
            .home
            .wheel_trial
            .as_ref()
            .is_some_and(|t| Rc::ptr_eq(ticket, t))
        {
            self.stop_wheel_trial(cx);
        }
    }
}
