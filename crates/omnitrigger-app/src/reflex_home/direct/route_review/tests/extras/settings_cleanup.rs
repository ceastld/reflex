use super::*;
use routes::SettingsCleanup;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    ClearOnly,
    Combined,
    OneSetting,
}

fn saved(before: &Wheels, run: Run) -> Wheels {
    let mut after = if run == Run::ClearOnly {
        before.clone()
    } else {
        expected(before, Case::Quick)
    };
    let wheel = &mut after.wheels[0];
    // 合成轮盘各布局的第五格都是独立的旧设置菜单。
    assert_eq!(before.wheels[0].slots[4].label, "设置菜单");
    wheel.slots.remove(4);
    for (app, original) in wheel
        .app_overrides
        .iter_mut()
        .zip(&before.wheels[0].app_overrides)
    {
        assert_eq!(original.slots[4].label, "设置菜单");
        if run == Run::OneSetting {
            app.slots[4].clone_from(&original.slots[4]);
        } else {
            app.slots.remove(4);
        }
    }
    after
}

fn open(
    view: &mut Workspace,
    change: &Rc<Change>,
    cx: &mut Context<Workspace>,
) -> Rc<SettingsCleanup> {
    let picks = view.home.route_picks.clone();
    view.open_settings_cleanup(change, &picks, cx);
    let cleanup = view.home.settings_cleanup.clone().unwrap();
    assert!(cleanup.selected.is_empty() && !cleanup.also_replace);
    assert!(cleanup
        .targets
        .iter()
        .all(|row| row.label == "设置菜单" && row.route == Route::EditWheel));
    assert_eq!(view.home.route_picks, picks);
    assert!(!Rc::ptr_eq(&view.home.route_picks, &picks));
    cleanup
}

impl Workspace {
    fn check_cleanup_scope(&mut self, request: &Request, cx: &mut Context<Self>) -> Rc<Change> {
        let path = settings::path();
        let pending = path.with_file_name("bindings.json.reflex-review");
        reflex::stage_checked(&path, request.clone(), true, |_| panic!()).unwrap();
        let bytes = std::fs::read(&pending).unwrap();
        self.reload_home(cx);
        let change = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
        self.quick_route_review(&change, &self.home.route_picks.clone(), None, cx);
        let all = self.home.route_picks.clone();
        self.quick_route_review(&change, &all, Some(Some("Chrome.EXE")), cx);
        self.open_settings_cleanup(&change, &all, cx);
        assert!(self.home.settings_cleanup.is_none());
        let chrome = self.home.route_picks.clone();
        let empty = open(self, &change, cx);
        assert_eq!((empty.targets.len(), empty.others), (1, 3));
        assert_eq!(empty.targets[0].process.as_deref(), Some("Chrome.EXE"));
        self.finish_settings_cleanup(&change, &empty, true, cx);
        assert!(self.home.settings_cleanup.is_some());
        self.toggle_settings_cleanup(&change, &empty, Some(1), cx);
        self.toggle_settings_cleanup(&change, &empty, Some(0), cx);
        let one = self.home.settings_cleanup.clone().unwrap();
        assert_eq!(one.selected, BTreeSet::from([0]));
        self.include_cleanup_replacements(&change, &empty, cx);
        self.finish_settings_cleanup(&change, &empty, false, cx);
        assert!(Rc::ptr_eq(
            self.home.settings_cleanup.as_ref().unwrap(),
            &one
        ));
        // 即使依赖全就绪，普通直连按钮也不能从清空页绕过核对。
        self.browser_connector_ui.simulate_installed(true);
        self.finish_route_review(&change, &self.home.route_picks.clone(), true, cx);
        self.browser_connector_ui.simulate_installed(false);
        self.finish_settings_cleanup(&change, &one, false, cx);
        assert!(self.home.settings_cleanup.is_none());
        assert_eq!(self.home.route_picks, chrome);
        assert!(!Rc::ptr_eq(&self.home.route_picks, &chrome));
        self.finish_settings_cleanup(&change, &one, true, cx);
        self.toggle_quick_group(
            &change,
            &self.home.route_picks.clone(),
            "设置菜单",
            Route::EditWheel,
            cx,
        );
        self.open_settings_cleanup(&change, &self.home.route_picks.clone(), cx);
        assert!(self.home.settings_cleanup.is_none());

        // Chrome 已暂缓，回到全部后只应列出另五个布局。
        self.quick_route_review(&change, &self.home.route_picks.clone(), None, cx);
        let five = open(self, &change, cx);
        assert_eq!((five.targets.len(), five.others), (5, 16));
        assert!(five
            .targets
            .iter()
            .all(|row| row.process.as_deref() != Some("Chrome.EXE")));
        self.toggle_settings_cleanup(&change, &five, None, cx);
        let checked = self.home.settings_cleanup.clone().unwrap();
        assert_eq!(checked.selected.len(), 5);
        self.toggle_settings_cleanup(&change, &checked, None, cx);
        let none = self.home.settings_cleanup.clone().unwrap();
        assert!(none.selected.is_empty());
        self.toggle_settings_cleanup(&change, &none, None, cx);
        let stale = self.home.settings_cleanup.clone().unwrap();
        assert_eq!(stale.selected.len(), 5);
        let picks = self.home.route_picks.clone();
        drop(self.home_review(self.home.draft.as_ref().unwrap(), cx));
        self.reload_home(cx);
        assert!(self.home.settings_cleanup.is_none() && self.home.route_previous.is_some());
        assert_eq!(self.home.route_picks, picks);
        let current = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
        self.finish_settings_cleanup(&change, &stale, true, cx);
        self.finish_settings_cleanup(&current, &stale, true, cx);
        assert_eq!(std::fs::read(&pending).unwrap(), bytes);
        assert_eq!(Wheels::load(&path).unwrap(), self.wheels);
        self.toggle_quick_group(
            &current,
            &self.home.route_picks.clone(),
            "设置菜单",
            Route::EditWheel,
            cx,
        );
        assert_eq!(self.home.route_picks, all);
        current
    }

    pub(super) fn check_settings_cleanup_flow(
        &mut self,
        before: &Wheels,
        request: &Request,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let bindings = std::fs::read(&path).unwrap();
        for run in [Run::ClearOnly, Run::Combined, Run::OneSetting] {
            let change = if run == Run::ClearOnly {
                self.check_cleanup_scope(request, cx)
            } else {
                self.reload_home(cx);
                let entry = super::local::remaining(self, before);
                super::local::open(self, &entry, cx)
            };
            assert_eq!(Wheels::load(&path).unwrap(), *before);
            let cleanup = open(self, &change, cx);
            assert_eq!((cleanup.targets.len(), cleanup.others), (6, 16));
            let single = (run == Run::OneSetting).then(|| {
                cleanup
                    .targets
                    .iter()
                    .position(|row| row.process.is_none())
                    .unwrap()
            });
            self.toggle_settings_cleanup(&change, &cleanup, single, cx);
            let chosen = self.home.settings_cleanup.clone().unwrap();
            assert_eq!(chosen.selected.len(), if single.is_some() { 1 } else { 6 });
            if run == Run::ClearOnly {
                let plugin = self.plugin_settings_error.replace("插件未就绪".into());
                self.finish_settings_cleanup(&change, &chosen, true, cx);
                self.plugin_settings_error = plugin;
            } else {
                self.include_cleanup_replacements(&change, &chosen, cx);
                let both = self.home.settings_cleanup.clone().unwrap();
                assert!(both.also_replace);
                self.finish_settings_cleanup(&change, &chosen, true, cx);
                assert!(self
                    .check_route_review(&change)
                    .unwrap_err()
                    .contains("连接器"));
                self.finish_settings_cleanup(&change, &both, true, cx);
                assert_eq!(Wheels::load(&path).unwrap(), *before);
                self.browser_connector_ui.simulate_installed(true);
                let plugin = self.plugin_settings_error.replace("插件未就绪".into());
                self.finish_settings_cleanup(&change, &both, true, cx);
                self.plugin_settings_error = plugin;
                assert_eq!(Wheels::load(&path).unwrap(), *before);
                let Some(Review::Local(active)) = &self.home.wheel_batch else {
                    panic!("缺依赖时应保留清空核对页")
                };
                drop(self.local_review(active, cx));
                self.finish_settings_cleanup(&change, &both, true, cx);
                self.browser_connector_ui.simulate_installed(false);
            }
            assert_eq!(self.wheels, saved(before, run));
            assert_eq!(Wheels::load(&path).unwrap(), self.wheels);
            assert!(self.home.settings_cleanup.is_none());
            assert!(reflex::pending(&path, false).unwrap().is_none());
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            let left = self
                .home
                .route_continue
                .as_ref()
                .map_or(0, |next| next.change.rows.len());
            assert_eq!(
                left,
                match run {
                    Run::ClearOnly => 16,
                    Run::Combined => 0,
                    Run::OneSetting => 5,
                }
            );
            let undo = self.home.wheel_undo.clone().unwrap();
            self.undo_retirement(&undo, cx).unwrap();
            assert_eq!(self.wheels, *before);
            assert_eq!(Wheels::load(&path).unwrap(), *before);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        }
    }
}
