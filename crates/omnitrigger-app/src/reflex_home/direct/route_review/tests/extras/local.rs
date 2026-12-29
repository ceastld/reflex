use super::*;

pub(super) fn open(
    view: &mut Workspace,
    entry: &Rc<Local>,
    cx: &mut Context<Workspace>,
) -> Rc<Change> {
    view.open_local_routes(entry, cx);
    let Some(Review::Local(active)) = &view.home.wheel_batch else {
        panic!("未打开本机轮盘核对页");
    };
    drop(view.local_review(active, cx));
    assert_eq!(view.home.route_previous.as_ref(), Some(&active.quick));
    assert_eq!(view.home.route_picks, active.quick);
    assert!(!Rc::ptr_eq(&view.home.route_picks, &active.quick));
    assert!(view.home.draft.is_none());
    active.change.clone()
}

pub(super) fn remaining(view: &Workspace, source: &Wheels) -> Rc<Local> {
    view.home
        .local_routes
        .iter()
        .find(|entry| entry.change.before == source.wheels[0])
        .cloned()
        .expect("刷新后仍可从首页打开剩余入口")
}

impl Workspace {
    pub(super) fn check_deferred_purposes(&mut self, cx: &mut Context<Self>) {
        let next = self.home.route_continue.clone().unwrap();
        assert_eq!(next.change.before, self.wheels.wheels[0]);
        let change = open(self, &next, cx);
        let active = self.home.route_picks.clone();
        let effective = change.effective_rows(&active);
        let rows = active.all_selected(&effective);
        assert_eq!(routes::Row::counts(rows.iter().copied()), (10, 0, 0));
        assert_eq!(
            rows.iter()
                .filter(|row| row.route == Route::EditWheel)
                .count(),
            6
        );
        self.toggle_quick_group(
            &change,
            &active,
            "云笔记",
            Route::EaClip(Verb::OpenFavorites),
            cx,
        );
        let edits = self.home.route_picks.clone();
        let rows = edits.all_selected(&effective);
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().all(|row| row.route == Route::EditWheel));
        let plugin = self.plugin_settings_error.replace("插件未就绪".into());
        self.check_route_review(&change).unwrap();
        self.plugin_settings_error = plugin;
        self.leave_quick_routes(&change, &edits, true, cx);
        assert!(self.home.wheel_batch.is_none());
    }

    pub(super) fn check_local_after_chrome(&mut self, before: &Wheels, cx: &mut Context<Self>) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let pending = path.with_file_name("bindings.json.reflex-review");
        let chrome = expected(before, Case::Chrome);
        let first = self.home.wheel_undo.clone().unwrap();
        let next = self.home.route_continue.clone().unwrap();
        assert_eq!(next.change.before, chrome.wheels[0]);
        let effective = next.change.effective_rows(&next.quick);
        let rows = next.quick.all_selected(&effective);
        assert!(rows
            .iter()
            .all(|r| r.process.as_deref() != Some("Chrome.EXE")));
        assert_eq!(routes::Row::counts(rows), (18, 0, 0));
        assert!(!pending.exists());

        let old = open(self, &next, cx);
        let initial = self.home.route_picks.clone();
        self.leave_quick_routes(&old, &initial, true, cx);
        assert!(self.home.wheel_batch.is_none());
        assert!(self.home.route_previous.is_none());
        assert_eq!(self.wheels, chrome);
        // 丢弃会话里的「继续」入口，模拟重启后仅从当前轮盘恢复剩余候选。
        self.home.route_continue = None;
        self.reload_home(cx);
        let entry = remaining(self, &chrome);
        let change = open(self, &entry, cx);
        let picks = self.home.route_picks.clone();
        assert!(!Rc::ptr_eq(&old, &change));
        self.finish_route_review(&old, &picks, true, cx);
        self.leave_quick_routes(&change, &initial, true, cx);
        assert!(self.home.wheel_batch.is_some());
        self.leave_quick_routes(&change, &picks, false, cx);
        let Some(Review::Local(detail)) = &self.home.wheel_batch else {
            panic!("逐格调整应留在本机核对页");
        };
        drop(self.local_review(detail, cx));
        assert!(self.home.route_previous.is_none());
        self.finish_route_review(&change, &self.home.route_picks.clone(), false, cx);
        assert!(self.home.wheel_batch.is_none());
        assert_eq!(Wheels::load(&path).unwrap(), chrome);
        assert!(!pending.exists());

        // 本机核对途中另有待确认方案落盘，不能绕过新方案或把它当作本机草稿丢弃。
        self.reload_home(cx);
        let entry = remaining(self, &chrome);
        let change = open(self, &entry, cx);
        let picks = self.home.route_picks.clone();
        self.check_route_review(&change).unwrap();
        let catalog = reflex::wheel_routes::list(&path, &chrome.wheels[0].id).unwrap();
        let request = Request {
            title: "另一个轮盘方案".into(),
            base: Some(catalog["base"].as_str().unwrap().into()),
            changes: vec![catalog["items"][0].clone()],
        };
        reflex::stage_checked(&path, request, true, |_| panic!()).unwrap();
        let bytes = std::fs::read(&pending).unwrap();
        self.finish_route_review(&change, &picks, true, cx);
        assert_eq!(Wheels::load(&path).unwrap(), chrome);
        self.reload_home(cx);
        self.open_local_routes(&entry, cx);
        self.finish_route_review(&change, &picks, false, cx);
        assert!(self.home.wheel_batch.is_none());
        assert_eq!(std::fs::read(&pending).unwrap(), bytes);
        let draft = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
        self.finish_route_review(&draft, &self.home.route_picks.clone(), false, cx);
        assert!(!pending.exists());

        // 只接续通用布局。缺少 EaClip 时不能部分提交，也不能覆盖 Chrome 的撤销记录。
        let entry = remaining(self, &chrome);
        let change = open(self, &entry, cx);
        let all = self.home.route_picks.clone();
        self.quick_route_review(&change, &all, Some(None), cx);
        let common = self.home.route_picks.clone();
        let effective = change.effective_rows(&common);
        let rows = common.all_selected(&effective);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.process.is_none()));
        self.finish_route_review(&change, &all, true, cx);
        assert!(self.has_wheel_draft(cx));
        assert!(!self.has_wheel_editor_draft(cx));
        self.wheel_moving = true;
        self.finish_route_review(&change, &common, true, cx);
        self.wheel_moving = false;
        assert!(self
            .home
            .notice
            .as_deref()
            .is_some_and(|m| m.contains("未保存的轮盘编辑")));
        assert_eq!(Wheels::load(&path).unwrap(), chrome);
        let plugin = self.plugin_settings_error.replace("插件未就绪".into());
        self.finish_route_review(&change, &common, true, cx);
        self.plugin_settings_error = plugin;
        assert_eq!(Wheels::load(&path).unwrap(), chrome);
        assert!(Rc::ptr_eq(&first, self.home.wheel_undo.as_ref().unwrap()));
        assert_eq!(self.home.route_picks, common);
        self.finish_route_review(&change, &common, true, cx);
        assert!(self.home.wheel_batch.is_none(), "{:?}", self.home.notice);
        let mut both = chrome.clone();
        both.wheels[0].slots = expected(before, Case::Quick).wheels[0].slots.clone();
        assert_eq!(self.wheels, both);
        assert_eq!(Wheels::load(&path).unwrap(), both);
        assert!(self.home.wheel_batch.is_none());
        assert!(self.home.route_previous.is_none());
        let remaining = self.home.route_continue.clone().unwrap();
        assert_eq!(
            remaining.quick.all_selected(&remaining.change.rows).len(),
            14
        );
        assert!(self.undo_retirement(&first, cx).is_err());
        let last = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&last, cx).unwrap();
        assert!(self.home.wheel_undo.is_none());
        assert_eq!(self.wheels, chrome);
        assert_eq!(Wheels::load(&path).unwrap(), chrome);
        self.open_local_routes(&remaining, cx);
        assert!(self.home.wheel_batch.is_none());
        assert!(!pending.exists());
    }
}
