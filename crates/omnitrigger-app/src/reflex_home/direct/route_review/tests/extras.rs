use super::*;
use routes::Route;
use std::collections::BTreeSet;

fn expected(before: &Wheels, clear_page: bool) -> Wheels {
    let mut result = before.clone();
    let wheel = &mut result.wheels[0];
    for (process, slots) in std::iter::once((None, &mut wheel.slots)).chain(
        wheel
            .app_overrides
            .iter_mut()
            .map(|app| (Some(app.process.as_str()), &mut app.slots)),
    ) {
        let desktop = process == Some("@desktop");
        for slot in slots.iter_mut() {
            let verb = match slot.label.as_str() {
                "选中收藏" if desktop => Verb::SaveSelectedFiles,
                "选中收藏" => Verb::CollectSelection,
                "网页收藏" if process == Some("Chrome.EXE") => Verb::SavePageLink,
                "网页收藏" if !desktop => Verb::SaveSelectedLink,
                "网页收藏" if !clear_page => Verb::SaveTypedLink,
                "云笔记" => Verb::OpenFavorites,
                "设置菜单" => {
                    slot.action = ActionSpec::EditWheel {};
                    slot.label = "编辑轮盘".into();
                    continue;
                }
                _ => continue,
            };
            slot.label = verb.wheel_label().into();
            slot.action = direct(verb);
        }
        if desktop && clear_page {
            slots.retain(|slot| slot.label != "网页收藏");
        }
    }
    result
}

impl Workspace {
    fn pick_extra_routes(&mut self, change: &Rc<Change>, clear_page: bool, cx: &mut Context<Self>) {
        let all: Vec<_> = (0..change.rows.len()).collect();
        let text: Vec<_> = all
            .iter()
            .copied()
            .filter(|&i| change.allows_text(i))
            .collect();
        assert_eq!(text.len(), 5);
        let desktop = all
            .iter()
            .copied()
            .find(|&i| change.alternative(i) == Some(Verb::SaveSelectedFiles))
            .unwrap();
        self.set_route_mode(
            change,
            &self.home.route_picks.clone(),
            &text,
            Verb::CollectSelection,
            cx,
        );
        self.set_route_mode(
            change,
            &self.home.route_picks.clone(),
            &[desktop],
            Verb::SaveSelectedFiles,
            cx,
        );
        let original = self.home.route_picks.clone();
        assert!(original.extra.is_none());
        assert_eq!(original.alternatives.len(), 6);
        self.show_route_extras(change, &original, cx);
        let shown = self.home.route_picks.clone();
        let extra = shown.extra.as_ref().unwrap();
        assert_eq!(extra.rows.len(), 12);
        assert!(extra.selected.is_empty());
        let group = |route| {
            extra
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| (row.route == route).then_some(i))
                .collect::<Vec<_>>()
        };
        let edit = group(Route::EditWheel);
        let notes = group(Route::EaClip(Verb::OpenFavorites));
        let pages = group(Route::EaClip(Verb::SaveTypedLink));
        let hidden = group(Route::ClearDisabledHide);
        assert_eq!(
            (edit.len(), notes.len(), pages.len(), hidden.len()),
            (6, 4, 1, 1)
        );
        let (page, hide) = (pages[0], hidden[0]);
        let pick = |view: &mut Self, indices: &[usize], cx: &mut Context<Self>| {
            view.toggle_route_extras(change, &view.home.route_picks.clone(), indices, cx);
        };
        // 桌面网页格即使重复传同一格也不能走批量入口，不同用途不能一起改。
        for indices in [
            [page, hide],
            [page, page],
            [edit[0], notes[0]],
            [edit[0], 12],
        ] {
            pick(self, &indices, cx);
            assert_eq!(self.home.route_picks, shown);
        }
        // 手填网址单独勾选时无需连接器。插件不可用也不能擅自改为清空。
        self.toggle_routes(change, &shown, &all, cx);
        pick(self, &[page], cx);
        self.check_route_review(change).unwrap();
        let typed = self.home.route_picks.clone();
        let previous = self.plugin_settings_error.replace("插件未就绪".into());
        assert!(self
            .check_route_review(change)
            .unwrap_err()
            .contains("手动收藏网址"));
        assert_eq!(self.home.route_picks, typed);
        self.plugin_settings_error = previous;

        self.switch_route_page(change, &typed, page, cx);
        let clearing = self.home.route_picks.clone();
        let switched = clearing.extra.as_ref().unwrap();
        assert_eq!(switched.rows[page].route, Route::ClearDesktopPage);
        assert!(switched.selected.is_empty());
        assert!(self.check_route_review(change).is_err());
        self.switch_route_page(change, &typed, page, cx);
        self.toggle_route_extras(change, &typed, &[page], cx);
        pick(self, &[page, page], cx);
        assert_eq!(self.home.route_picks, clearing);
        pick(self, &[page], cx);
        self.toggle_routes(change, &self.home.route_picks.clone(), &all, cx);
        pick(self, &[hide], cx);
        let one = self.home.route_picks.clone();
        assert_eq!(
            one.extra.as_ref().unwrap().selected,
            BTreeSet::from([page, hide])
        );
        self.show_route_extras(change, &one, cx);
        assert_eq!(self.home.route_picks, original);
        self.show_route_extras(change, &self.home.route_picks.clone(), cx);
        assert_eq!(self.home.route_picks, shown);
        // 重新展开后即使值相同，旧页也不能改选、收回、保存或丢弃。
        self.toggle_route_extras(change, &shown, &[hide], cx);
        self.show_route_extras(change, &shown, cx);
        self.finish_route_review(change, &shown, true, cx);
        self.finish_route_review(change, &shown, false, cx);
        assert_eq!(self.home.route_picks, shown);
        assert!(self.home.draft.is_some());

        pick(self, &edit, cx);
        let desktop_edit = edit
            .iter()
            .copied()
            .find(|&i| extra.rows[i].process.as_deref() == Some("@desktop"))
            .unwrap();
        self.select_route_layout(change, &self.home.route_picks.clone(), desktop, cx);
        let only = self.home.route_picks.clone();
        assert_eq!(only.selected_rows(&change.rows).len(), 1);
        assert_eq!(
            only.extra.as_ref().unwrap().selected,
            BTreeSet::from([desktop_edit])
        );
        self.toggle_routes(change, &only, &all, cx);
        assert!(self.home.route_picks.skipped.is_empty());
        assert_eq!(self.home.route_picks.extra, only.extra);
        pick(self, &edit, cx);
        pick(self, &notes, cx);
        if clear_page {
            self.switch_route_page(change, &self.home.route_picks.clone(), page, cx);
        }
        pick(self, &[page], cx);
        let chosen = &self.home.route_picks;
        let selected = &chosen.extra.as_ref().unwrap().selected;
        assert_eq!(selected.len(), 11);
        assert!(!selected.contains(&hide));
        assert_eq!(chosen.alternatives, original.alternatives);
        assert_eq!(
            routes::Row::counts(chosen.all_selected(&change.rows)),
            if clear_page { (21, 0, 1) } else { (22, 0, 0) }
        );
    }

    pub(super) fn check_extra_routes(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let bindings = std::fs::read(&path).unwrap();
        let original = self.wheels.clone();
        let mut before = original.clone();
        before.wheels[0] = routes::tests::collection_and_extras();
        let id = before.wheels[0].id.clone();
        before
            .save_changes(&path, &original, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        self.select_wheel(id.clone(), cx);
        let catalog = reflex::wheel_routes::list(&path, &id).unwrap();
        let request = Request {
            title: "选区和网页收藏".into(),
            base: Some(catalog["base"].as_str().unwrap().into()),
            changes: catalog["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| {
                    matches!(
                        item["wheel_route"]["action"].as_str(),
                        Some("collect-copy" | "save-page-link" | "save-selected-link")
                    )
                })
                .cloned()
                .collect(),
        };
        assert_eq!(request.changes.len(), 11);
        for clear_page in [false, true] {
            reflex::stage_checked(&path, request.clone(), true, |_| panic!()).unwrap();
            let pending = path.with_file_name("bindings.json.reflex-review");
            let bytes = std::fs::read(&pending).unwrap();
            self.reload_home(cx);
            let change = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
            assert_eq!(change.rows.len(), 11);
            self.pick_extra_routes(&change, clear_page, cx);
            let selected = self.home.route_picks.clone();
            self.reload_home(cx);
            assert_eq!(self.home.route_picks, selected);
            let loaded = self.home.draft.as_ref().unwrap();
            drop(self.home_review(loaded, cx));
            let current = loaded.routes.clone().unwrap();
            let picks = self.home.route_picks.clone();
            self.show_route_extras(&change, &picks, cx);
            assert!(Rc::ptr_eq(&self.home.route_picks, &picks));
            assert!(self
                .close_route_review(&current, true, cx)
                .unwrap_err()
                .contains("连接器"));
            assert_eq!(std::fs::read(&pending).unwrap(), bytes);
            assert_eq!(Wheels::load(&path).unwrap(), before);

            self.browser_connector_ui.simulate_installed(true);
            drop(self.home_review(self.home.draft.as_ref().unwrap(), cx));
            self.finish_route_review(&current, &picks, true, cx);
            self.browser_connector_ui.simulate_installed(false);
            assert!(reflex::pending(&path, false).unwrap().is_none());
            assert_eq!(*self.home.route_picks, Picks::default());
            assert_eq!(self.wheels, expected(&before, clear_page));
            assert_eq!(Wheels::load(&path).unwrap(), self.wheels);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            let undo = self.home.wheel_undo.clone().unwrap();
            self.undo_retirement(&undo, cx).unwrap();
            assert_eq!(self.wheels, before);
            assert_eq!(Wheels::load(&path).unwrap(), before);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        }
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
    }
}
