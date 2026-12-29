//! 单独核对要留空的原「设置菜单」格。进入和返回均不改变紧凑页的原勾选。
use super::*;
use routes::SettingsCleanup;

impl Workspace {
    pub(super) fn reviewed_picks(&self, change: &Change) -> Result<Rc<Picks>, String> {
        let original = &self.home.route_picks;
        let Some(cleanup) = &self.home.settings_cleanup else {
            return Ok(original.clone());
        };
        let scope = self
            .home
            .route_quick
            .as_deref()
            .and_then(|all| self.home.route_filter.picked(change, all));
        if self.home.route_previous.is_none() || scope.as_ref() != Some(original.as_ref()) {
            return Err("预选范围已变化，请返回重新核对。".into());
        }
        cleanup.picks(change, original).map(Rc::new)
    }

    fn showing_settings_cleanup(&self, change: &Rc<Change>, shown: &Rc<SettingsCleanup>) -> bool {
        self.page == crate::Page::Home
            && self.home.route_previous.is_some()
            && self
                .active_routes()
                .is_some_and(|current| Rc::ptr_eq(current, change))
            && self
                .home
                .settings_cleanup
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, shown))
    }

    fn update_settings_cleanup(&mut self, next: Option<SettingsCleanup>, cx: &mut Context<Self>) {
        if next.is_some() != self.home.settings_cleanup.is_some() {
            self.home.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        // 进出页面后，先前排队的普通「确认替换」回调同样必须失效。
        self.home.route_picks = Rc::new((*self.home.route_picks).clone());
        self.home.settings_cleanup = next.map(Rc::new);
        self.home.notice = None;
        cx.notify();
    }

    pub(in crate::reflex_home::direct) fn open_settings_cleanup(
        &mut self,
        change: &Rc<Change>,
        picks: &Rc<Picks>,
        cx: &mut Context<Self>,
    ) {
        if !self.current_route_snapshot(change, picks)
            || self.home.route_previous.is_none()
            || self.test_data
            || self.page != crate::Page::Home
            || self.home.invalid.is_some()
            || self.recording
            || self.legacy_close_requested
        {
            return;
        }
        if let Some(cleanup) = SettingsCleanup::new(change, picks) {
            self.update_settings_cleanup(Some(cleanup), cx);
        }
    }

    pub(in crate::reflex_home::direct) fn toggle_settings_cleanup(
        &mut self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.showing_settings_cleanup(change, shown) {
            return;
        }
        let mut next = (**shown).clone();
        if let Some(i) = index {
            if i >= next.targets.len() {
                return;
            }
            if !next.selected.insert(i) {
                next.selected.remove(&i);
            }
        } else if next.selected.len() == next.targets.len() {
            next.selected.clear();
        } else {
            next.selected.extend(0..next.targets.len());
        }
        self.update_settings_cleanup(Some(next), cx);
    }

    pub(in crate::reflex_home::direct) fn include_cleanup_replacements(
        &mut self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        cx: &mut Context<Self>,
    ) {
        if !self.showing_settings_cleanup(change, shown) || shown.others == 0 {
            return;
        }
        let mut next = (**shown).clone();
        next.also_replace = !next.also_replace;
        self.update_settings_cleanup(Some(next), cx);
    }

    pub(in crate::reflex_home::direct) fn finish_settings_cleanup(
        &mut self,
        change: &Rc<Change>,
        shown: &Rc<SettingsCleanup>,
        save: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.showing_settings_cleanup(change, shown) {
            return;
        }
        if !save {
            self.update_settings_cleanup(None, cx);
        } else if let Err(reason) = self.close_route_review(change, true, cx) {
            self.home.notice = Some(reason);
            cx.notify();
        }
    }
}
