use super::*;
use crate::Page;

impl Workspace {
    pub(super) fn check_wheel_trial(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let files = || {
            [
                "bindings.json",
                "wheels.json",
                "bindings.json.reflex-review",
                "bindings.json.reflex-undo",
            ]
            .map(|name| std::fs::read(path.with_file_name(name)).unwrap())
        };
        let before = files();
        let wheels = self.wheels.clone();
        let listener = (self.listen, self.ready, self.paused);
        let notice = self.home.notice.take();
        assert_eq!(self.page, Page::Home);
        assert!(!self.test_data);
        assert!(self.home.wheel_trial.is_none() && self.home.route_previous.is_none());
        let change = self.active_routes().unwrap().clone();
        let original = self.home.route_picks.clone();
        self.quick_route_review(&change, &original, None, cx);
        let all = self.home.route_picks.clone();
        assert_eq!(all.all_selected(&change.rows).len(), 22);
        assert!(self.home.wheel_trial.is_none());

        // 只设置窗口内的状态，不启动监听，也不发送真实输入。
        for (listen, ready, paused, test) in [
            (false, true, false, false),
            (true, false, false, false),
            (true, true, true, false),
            (true, true, false, true),
        ] {
            (self.listen, self.ready, self.paused, self.test_data) = (listen, ready, paused, test);
            self.arm_wheel_trial(&change, &all, cx);
            assert!(self.home.wheel_trial.is_none());
            assert!(Rc::ptr_eq(&all, &self.home.route_picks));
        }
        (self.listen, self.ready, self.paused, self.test_data) = (true, true, false, false);
        self.arm_wheel_trial(&change, &original, cx);
        assert!(self.home.wheel_trial.is_none());
        self.arm_wheel_trial(&change, &all, cx);
        let first = self.home.wheel_trial.clone().unwrap();
        assert_eq!(first.plan.count(), 16);
        // 后台扩展就绪会同步监听，不能让尚未呼出的试用静默退回原动作。
        assert!(self.backend.is_none());
        let error = self.error.take();
        self.sync_bindings();
        self.error = error;
        assert!(self.verify_wheel_trial(&first));
        self.paused = true;
        assert!(!self.verify_wheel_trial(&first));
        self.paused = false;
        drop(self.home_review(self.home.draft.as_ref().unwrap(), cx));

        // 既拒绝切换前排队的操作，也拒绝试用期间用当前快照保存或改选。
        let active = self.home.route_picks.clone();
        assert!(!Rc::ptr_eq(&all, &active));
        for snapshot in [&all, &active] {
            self.finish_route_review(&change, snapshot, true, cx);
            self.toggle_quick_group(&change, snapshot, "设置菜单", Route::EditWheel, cx);
            self.leave_quick_routes(&change, snapshot, true, cx);
        }
        assert!(self
            .close_route_review(&change, true, cx)
            .unwrap_err()
            .contains("试用"));
        assert!(self.verify_wheel_trial(&first));
        assert_eq!(files(), before);
        self.cancel_wheel_trial(&first, cx);
        assert!(self.home.wheel_trial.is_none());
        assert!(!self.verify_wheel_trial(&first));
        assert_eq!(self.home.route_picks, all);
        self.arm_wheel_trial(&change, &active, cx);
        assert!(self.home.wheel_trial.is_none());

        // Chrome 的四格中有一格是编辑轮盘。旧的取消按钮不能结束新试用。
        self.quick_route_review(
            &change,
            &self.home.route_picks.clone(),
            Some(Some("Chrome.EXE")),
            cx,
        );
        let chrome = self.home.route_picks.clone();
        self.arm_wheel_trial(&change, &chrome, cx);
        let second = self.home.wheel_trial.clone().unwrap();
        assert_eq!(second.plan.count(), 3);
        self.check_trial_projection(&second);
        self.cancel_wheel_trial(&first, cx);
        assert!(self.verify_wheel_trial(&second));
        self.reload_home(cx);
        assert!(self.home.wheel_trial.is_none());
        assert!(!self.verify_wheel_trial(&second));
        assert_eq!(self.home.route_picks, chrome);
        self.arm_wheel_trial(&change, &self.home.route_picks.clone(), cx);
        assert!(self.home.wheel_trial.is_none());

        let current = self.active_routes().unwrap().clone();
        self.arm_wheel_trial(&current, &self.home.route_picks.clone(), cx);
        let last = self.home.wheel_trial.clone().unwrap();
        self.open_page(Page::History, cx);
        assert!(self.home.wheel_trial.is_none());
        assert!(!self.verify_wheel_trial(&last));
        (self.listen, self.ready, self.paused) = listener;
        self.open_page(Page::Home, cx);
        let current = self.active_routes().unwrap().clone();
        self.leave_quick_routes(&current, &self.home.route_picks.clone(), true, cx);
        assert!(self.home.route_previous.is_none());
        assert_eq!(self.home.route_picks, original);
        self.home.notice = notice;
        assert_eq!(self.wheels, wheels);
        assert_eq!(files(), before);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
    }
}
