use super::*;
use crate::reflex_home::direct::tests::plugin;
use routes::Route;
use std::collections::BTreeSet;

impl Workspace {
    pub(super) fn check_text_collection(&mut self, request: &Request, cx: &mut Context<Self>) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let pending = path.with_file_name("bindings.json.reflex-review");
        let bindings = std::fs::read(&path).unwrap();
        let before = self.wheels.clone();
        let stage = |view: &mut Self, cx: &mut Context<Self>| {
            reflex::stage_checked(&path, request.clone(), true, |_| panic!()).unwrap();
            view.reload_home(cx);
            assert_eq!(*view.home.route_picks, Picks::default());
            view.home.draft.as_ref().unwrap().routes.clone().unwrap()
        };
        self.browser_connector_ui.simulate_installed(true);
        let change = stage(self, cx);
        let eligible: Vec<_> = (0..change.rows.len())
            .filter(|&i| change.allows_text(i))
            .collect();
        assert_eq!(eligible.len(), 5);
        let copy = |process| {
            change
                .rows
                .iter()
                .position(|row| {
                    row.process.as_deref() == process
                        && row.route == Route::EaClip(Verb::CollectCopy)
                })
                .unwrap()
        };
        let common = copy(None);
        let desktop = copy(Some("@desktop"));
        let chrome = copy(Some("Chrome.EXE"));
        assert!(!change.allows_text(desktop));
        let initial = self.home.route_picks.clone();
        for invalid in [desktop, change.rows.len()] {
            self.set_route_mode(
                &change,
                &initial,
                &[common, invalid],
                Verb::CollectSelection,
                cx,
            );
            assert!(Rc::ptr_eq(&initial, &self.home.route_picks));
        }
        self.set_route_mode(&change, &initial, &[common], Verb::CollectSelection, cx);
        let single = self.home.route_picks.clone();
        assert_eq!(
            single.alternatives.get(&common),
            Some(&Verb::CollectSelection)
        );
        self.set_route_mode(&change, &initial, &[common], Verb::CollectCopy, cx);
        self.finish_route_review(&change, &initial, true, cx);
        self.finish_route_review(&change, &initial, false, cx);
        assert!(Rc::ptr_eq(&single, &self.home.route_picks));
        assert!(reflex::pending(&path, false).unwrap().is_some());
        self.finish_route_review(&change, &single, false, cx);
        assert!(reflex::pending(&path, false).unwrap().is_none());
        assert_eq!(Wheels::load(&path).unwrap(), before);

        let draft = stage(self, cx);
        assert_eq!(draft, change);
        let original = std::fs::read(&pending).unwrap();
        let initial = self.home.route_picks.clone();
        self.set_route_mode(&draft, &initial, &eligible, Verb::CollectSelection, cx);
        let all = self.home.route_picks.clone();
        assert!(all.alternatives.keys().eq(&eligible));
        self.toggle_routes(&draft, &all, &[common], cx);
        let partial = self.home.route_picks.clone();
        assert_eq!(partial.skipped, BTreeSet::from([common]));
        let shown = draft.effective_rows(&partial);
        assert_eq!(shown[common].route, Route::EaClip(Verb::CollectSelection));
        assert_eq!(partial.selected_rows(&shown).len(), 10);
        self.set_route_mode(&draft, &partial, &eligible, Verb::CollectCopy, cx);
        assert_eq!(self.home.route_picks.alternatives, all.alternatives);
        self.reload_home(cx);
        assert_eq!(self.home.route_picks, partial);
        let loaded = self.home.draft.as_ref().unwrap();
        drop(self.home_review(loaded, cx));
        let current = loaded.routes.clone().unwrap();
        let refreshed = self.home.route_picks.clone();
        self.set_route_mode(&draft, &refreshed, &[chrome], Verb::CollectCopy, cx);
        assert!(Rc::ptr_eq(&self.home.route_picks, &refreshed));
        self.toggle_routes(&current, &refreshed, &[common], cx);
        assert_eq!(self.home.route_picks, all);
        let active = self.home.route_picks.clone();
        self.set_route_mode(&current, &active, &[chrome], Verb::CollectCopy, cx);
        let text = self.home.route_picks.clone();
        self.set_route_mode(&current, &text, &[chrome], Verb::SaveSelectedFiles, cx);
        assert!(Rc::ptr_eq(&text, &self.home.route_picks));
        self.set_route_mode(&current, &text, &[desktop], Verb::SaveSelectedFiles, cx);
        let picks = self.home.route_picks.clone();
        self.finish_route_review(&current, &text, true, cx);
        assert!(Rc::ptr_eq(&picks, &self.home.route_picks));
        let rows = current.effective_rows(&picks);
        assert_eq!(rows.len(), 11);
        for (i, row) in rows.iter().enumerate() {
            if i == desktop {
                assert_eq!(row.route, Route::EaClip(Verb::SaveSelectedFiles));
            } else if eligible.contains(&i) && i != chrome {
                assert_eq!(row.route, Route::EaClip(Verb::CollectSelection));
            } else {
                assert_eq!(row, &current.rows[i]);
            }
        }
        assert_eq!(std::fs::read(&pending).unwrap(), original);
        assert_eq!(Wheels::load(&path).unwrap(), before);
        self.finish_route_review(&current, &picks, true, cx);
        self.browser_connector_ui.simulate_installed(false);
        let mut expected = before.clone();
        expected.wheels[0].clone_from(&change.after);
        let wheel = &mut expected.wheels[0];
        let text = |slot: &mut crate::wheels::WheelSlot| {
            slot.label = "选中收藏".into();
            slot.action = plugin(Verb::CollectSelection);
        };
        text(&mut wheel.slots[0]);
        for app in &mut wheel.app_overrides {
            if app.process == "@desktop" {
                app.slots[0].label = "收藏选中文件".into();
                app.slots[0].action = plugin(Verb::SaveSelectedFiles);
            } else if app.process != "Chrome.EXE" {
                text(&mut app.slots[0]);
            }
        }
        assert_eq!(Wheels::load(&path).unwrap(), expected);
        assert_eq!(self.wheels, expected);
        assert!(reflex::pending(&path, false).unwrap().is_none());
        assert_eq!(*self.home.route_picks, Picks::default());
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        let undo = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&undo, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), before);
        assert_eq!(std::fs::read(&path).unwrap(), bindings);
    }
}
