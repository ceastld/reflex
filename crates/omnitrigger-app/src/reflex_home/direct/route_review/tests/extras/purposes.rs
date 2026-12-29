use super::*;

const EDIT: (&str, Route) = ("设置菜单", Route::EditWheel);
const NOTES: (&str, Route) = ("云笔记", Route::EaClip(Verb::OpenFavorites));
const TEXT: (&str, Route) = ("选中收藏", Route::EaClip(Verb::CollectSelection));
const PAGE: (&str, Route) = ("网页收藏", Route::EaClip(Verb::SavePageLink));
const CHROME: Option<&str> = Some("Chrome.EXE");

impl Workspace {
    pub(super) fn check_quick_purposes(&mut self, change: &Rc<Change>, cx: &mut Context<Self>) {
        let choose = |view: &mut Self, (label, route), cx: &mut Context<Self>| {
            view.toggle_quick_group(change, &view.home.route_picks.clone(), label, route, cx);
        };
        let count = |view: &Self| view.home.route_picks.all_selected(&change.rows).len();
        self.toggle_routes(change, &self.home.route_picks.clone(), &[0], cx);
        let previous = self.home.route_picks.clone();
        choose(self, TEXT, cx);
        assert_eq!(self.home.route_picks, previous);
        self.quick_route_review(change, &previous, None, cx);
        let all = self.home.route_picks.clone();
        assert_eq!(count(self), 22);
        self.quick_route_review(change, &all, Some(CHROME), cx);
        let chrome = self.home.route_picks.clone();
        assert_eq!(count(self), 4);

        // 同名不同用途、有效替代前的复制动作，以及旧布局快照都不能命中。
        choose(self, ("云笔记", Route::EditWheel), cx);
        choose(self, ("选中收藏", Route::EaClip(Verb::CollectCopy)), cx);
        self.toggle_quick_group(change, &all, EDIT.0, EDIT.1, cx);
        assert_eq!(self.home.route_picks, chrome);
        choose(self, TEXT, cx);
        choose(self, EDIT, cx);
        let partial = self.home.route_picks.clone();
        assert_eq!(count(self), 2);
        self.toggle_quick_group(change, &chrome, NOTES.0, NOTES.1, cx);
        self.leave_quick_routes(change, &chrome, true, cx);
        assert_eq!(self.home.route_picks, partial);
        self.quick_route_review(change, &partial, None, cx);
        assert_eq!(count(self), 20);
        drop(self.home_review(self.home.draft.as_ref().unwrap(), cx));
        let effective = change.effective_rows(&all);
        let rows = self.home.route_picks.all_selected(&effective);
        assert!(rows
            .iter()
            .filter(|r| r.process.as_deref() == CHROME)
            .all(|r| r.route == NOTES.1 || r.route == PAGE.1));
        // 从部分勾选恢复整组，只影响同一用途。
        choose(self, EDIT, cx);
        assert_eq!(count(self), 21);
        choose(self, TEXT, cx);
        assert_eq!(self.home.route_picks, all);

        self.quick_route_review(change, &self.home.route_picks.clone(), Some(CHROME), cx);
        for group in [TEXT, PAGE, EDIT, NOTES] {
            choose(self, group, cx);
        }
        let empty = self.home.route_picks.clone();
        assert_eq!(count(self), 0);
        drop(self.home_review(self.home.draft.as_ref().unwrap(), cx));
        assert!(self
            .check_route_review(change)
            .unwrap_err()
            .contains("至少选择"));
        self.finish_route_review(change, &empty, true, cx);
        assert!(self.home.draft.is_some());
        choose(self, EDIT, cx);
        assert_eq!(count(self), 1);
        choose(self, EDIT, cx);
        self.quick_route_review(change, &self.home.route_picks.clone(), None, cx);
        assert_eq!(count(self), 18);
        self.quick_route_review(change, &self.home.route_picks.clone(), Some(CHROME), cx);
        assert_eq!(self.home.route_picks, empty);
        self.leave_quick_routes(change, &self.home.route_picks.clone(), true, cx);
        assert_eq!(self.home.route_picks, previous);
        assert_eq!(self.home.route_filter, routes::QuickFilter::default());

        self.quick_route_review(change, &self.home.route_picks.clone(), None, cx);
        assert_eq!(self.home.route_picks, all);
        choose(self, EDIT, cx);
        assert_eq!(count(self), 16);
        choose(self, NOTES, cx);
        let final_picks = &self.home.route_picks;
        assert_eq!(count(self), 12);
        assert_eq!(final_picks.alternatives, all.alternatives);
        assert_eq!(final_picks.extra.as_ref().unwrap().selected.len(), 1);
        assert_eq!(self.home.route_quick.as_ref(), Some(&all));
    }

    pub(super) fn check_refreshed_purposes(&mut self, change: &Rc<Change>, cx: &mut Context<Self>) {
        self.quick_route_review(change, &self.home.route_picks.clone(), Some(CHROME), cx);
        let picks = self.home.route_picks.clone();
        let effective = change.effective_rows(&picks);
        let rows = picks.all_selected(&effective);
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .all(|r| r.process.as_deref() == CHROME && (r.route == TEXT.1 || r.route == PAGE.1)));
        self.quick_route_review(change, &picks, None, cx);
    }
}
