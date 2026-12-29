use super::*;
use routes::Route;
use std::collections::BTreeSet;

#[cfg(test)]
mod history_cell;
mod local;
mod note_targets;
mod purposes;
mod settings_cleanup;
mod wheel_trial;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Manual,
    ClearPage,
    Quick,
    ByPurpose,
    Chrome,
    Continue,
}

fn expected(before: &Wheels, case: Case) -> Wheels {
    let mut result = before.clone();
    let wheel = &mut result.wheels[0];
    for (process, slots) in std::iter::once((None, &mut wheel.slots)).chain(
        wheel
            .app_overrides
            .iter_mut()
            .map(|app| (Some(app.process.as_str()), &mut app.slots)),
    ) {
        if matches!(case, Case::Chrome | Case::Continue) && process != Some("Chrome.EXE") {
            continue;
        }
        let desktop = process == Some("@desktop");
        for slot in slots.iter_mut() {
            let verb = match slot.label.as_str() {
                "选中收藏" if desktop => Verb::SaveSelectedFiles,
                "选中收藏" => Verb::CollectSelection,
                "网页收藏" if process == Some("Chrome.EXE") => Verb::SavePageLink,
                "网页收藏" if !desktop => Verb::SaveSelectedLink,
                "网页收藏" if case != Case::ClearPage => Verb::SaveTypedLink,
                "云笔记" if case != Case::ByPurpose => Verb::OpenFavorites,
                "设置菜单" if case != Case::ByPurpose => {
                    slot.action = ActionSpec::EditWheel {};
                    slot.label = "编辑轮盘".into();
                    continue;
                }
                _ => continue,
            };
            slot.label = verb.wheel_label().into();
            slot.action = direct(verb);
        }
        if desktop && case == Case::ClearPage {
            slots.retain(|slot| slot.label != "网页收藏");
        }
    }
    result
}

impl Workspace {
    fn check_quick_picks(&mut self, change: &Rc<Change>, cx: &mut Context<Self>) {
        // 退回时连原来单独勾选的清空也应恢复，预选本身不能沿用这次清空。
        let initial = self.home.route_picks.clone();
        self.toggle_routes(change, &initial, &[0], cx);
        self.show_route_extras(change, &self.home.route_picks.clone(), cx);
        let shown = self.home.route_picks.clone();
        let page = shown.extra.as_ref().unwrap().alternate_page.unwrap().0;
        self.switch_route_page(change, &shown, page, cx);
        self.toggle_route_extras(change, &self.home.route_picks.clone(), &[page], cx);
        let previous = self.home.route_picks.clone();
        assert_eq!(
            routes::Row::counts(previous.all_selected(&change.rows)),
            (10, 0, 1)
        );
        self.quick_route_review(change, &previous, Some(None), cx);
        assert!(self.home.route_previous.is_none());
        assert_eq!(self.home.route_picks, previous);

        self.quick_route_review(change, &previous, None, cx);
        let quick = self.home.route_picks.clone();
        assert_eq!(self.home.route_previous.as_ref(), Some(&previous));
        assert_eq!(self.home.route_quick.as_ref(), Some(&quick));
        let effective = change.effective_rows(&quick);
        let rows = quick.all_selected(&effective);
        assert_eq!(routes::Row::counts(rows.iter().copied()), (22, 0, 0));
        let count = |verb| {
            rows.iter()
                .filter(|row| row.route == Route::EaClip(verb))
                .count()
        };
        assert_eq!(count(Verb::CollectSelection), 5);
        assert_eq!(count(Verb::SaveSelectedFiles), 1);
        assert_eq!(count(Verb::SaveTypedLink), 1);
        assert_eq!(count(Verb::CollectCopy), 0);
        assert_eq!(quick.extra.as_ref().unwrap().selected.len(), 11);

        // 紧凑页不能套用逐格编辑事件、丢弃待确认文件或选中不存在的布局。
        let text = (0..change.rows.len())
            .find(|&i| change.allows_text(i))
            .unwrap();
        self.toggle_routes(change, &quick, &[0], cx);
        self.set_route_mode(change, &quick, &[text], Verb::CollectCopy, cx);
        self.select_route_layout(change, &quick, 0, cx);
        self.toggle_route_extras(change, &quick, &[page], cx);
        self.switch_route_page(change, &quick, page, cx);
        self.show_route_extras(change, &quick, cx);
        self.finish_route_review(change, &quick, false, cx);
        self.quick_route_review(change, &quick, Some(Some("missing.exe")), cx);
        assert_eq!(self.home.route_picks, quick);
        assert!(self.home.draft.is_some());

        // 通用布局不依赖 Chrome。此时套用上一页的保存回调会错误提交四格。
        self.quick_route_review(change, &quick, Some(None), cx);
        let common = self.home.route_picks.clone();
        let rows = common.all_selected(&effective);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.process.is_none()));
        self.check_route_review(change).unwrap();
        let plugin = self.plugin_settings_error.replace("插件未就绪".into());
        assert!(self.close_route_review(change, true, cx).is_err());
        self.plugin_settings_error = plugin;
        self.finish_route_review(change, &quick, true, cx);
        self.leave_quick_routes(change, &quick, true, cx);
        assert_eq!(self.home.route_picks, common);
        assert_eq!(self.home.route_previous.as_ref(), Some(&previous));
        self.leave_quick_routes(change, &common, true, cx);
        assert!(self.home.route_previous.is_none());
        assert_eq!(self.home.route_picks, previous);
        self.finish_route_review(change, &previous, false, cx);
        assert!(self.home.draft.is_some());

        // 另一种返回保留预选，可继续逐格调整。已退出的紧凑页不能放弃方案。
        self.quick_route_review(change, &self.home.route_picks.clone(), None, cx);
        let active = self.home.route_picks.clone();
        self.leave_quick_routes(change, &active, false, cx);
        assert!(self.home.route_previous.is_none());
        assert_eq!(self.home.route_picks, quick);
        self.finish_route_review(change, &active, false, cx);
        assert!(self.home.draft.is_some());
        self.toggle_routes(change, &self.home.route_picks.clone(), &[text], cx);
        assert_eq!(self.home.route_picks.skipped, BTreeSet::from([text]));
        self.quick_route_review(change, &self.home.route_picks.clone(), None, cx);
        assert_eq!(self.home.route_picks, quick);
    }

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
        self.check_history_cells(&before, false, cx);
        assert!(!path.with_file_name("bindings.json.reflex-review").exists());
        for case in [
            Case::Manual,
            Case::ClearPage,
            Case::Quick,
            Case::ByPurpose,
            Case::Chrome,
            Case::Continue,
        ] {
            reflex::stage_checked(&path, request.clone(), true, |_| panic!()).unwrap();
            let pending = path.with_file_name("bindings.json.reflex-review");
            let bytes = std::fs::read(&pending).unwrap();
            self.reload_home(cx);
            if case == Case::Manual {
                self.check_history_cells(&before, true, cx);
                self.check_wheel_trial(cx);
                assert_eq!(std::fs::read(&pending).unwrap(), bytes);
            }
            let change = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
            assert_eq!(change.rows.len(), 11);
            match case {
                Case::Manual | Case::ClearPage => {
                    self.pick_extra_routes(&change, case == Case::ClearPage, cx)
                }
                Case::Quick => self.check_quick_picks(&change, cx),
                Case::ByPurpose => self.check_quick_purposes(&change, cx),
                Case::Chrome | Case::Continue => {
                    self.quick_route_review(&change, &self.home.route_picks.clone(), None, cx);
                    self.quick_route_review(
                        &change,
                        &self.home.route_picks.clone(),
                        Some(Some("Chrome.EXE")),
                        cx,
                    );
                    let effective = change.effective_rows(&self.home.route_picks);
                    let rows = self.home.route_picks.all_selected(&effective);
                    assert_eq!(rows.len(), 4);
                    assert!(rows
                        .iter()
                        .all(|row| row.process.as_deref() == Some("Chrome.EXE")));
                }
            }
            let selected = self.home.route_picks.clone();
            let previous = self.home.route_previous.clone();
            let filter = self.home.route_filter.clone();
            assert_eq!(
                previous.is_some(),
                matches!(
                    case,
                    Case::Quick | Case::ByPurpose | Case::Chrome | Case::Continue
                )
            );
            self.reload_home(cx);
            assert_eq!(self.home.route_picks, selected);
            assert_eq!(self.home.route_previous, previous);
            assert_eq!(self.home.route_filter, filter);
            let loaded = self.home.draft.as_ref().unwrap();
            drop(self.home_review(loaded, cx));
            let current = loaded.routes.clone().unwrap();
            if case == Case::ByPurpose {
                self.check_refreshed_purposes(&current, cx);
                assert_eq!(self.home.route_picks, selected);
            }
            let picks = self.home.route_picks.clone();
            self.leave_quick_routes(&change, &picks, true, cx);
            self.quick_route_review(&change, &picks, None, cx);
            self.toggle_quick_group(&change, &picks, "设置菜单", Route::EditWheel, cx);
            assert_eq!(self.home.route_previous, previous);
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
            self.finish_route_review(&change, &picks, true, cx);
            assert_eq!(std::fs::read(&pending).unwrap(), bytes);
            assert_eq!(Wheels::load(&path).unwrap(), before);
            self.finish_route_review(&current, &picks, true, cx);
            self.browser_connector_ui.simulate_installed(false);
            assert!(reflex::pending(&path, false).unwrap().is_none());
            assert_eq!(*self.home.route_picks, Picks::default());
            assert_eq!(self.home.route_filter, routes::QuickFilter::default());
            assert!(self.home.route_quick.is_none() && self.home.route_previous.is_none());
            assert_eq!(self.wheels, expected(&before, case));
            assert_eq!(Wheels::load(&path).unwrap(), self.wheels);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            if case == Case::Continue {
                self.check_local_after_chrome(&before, cx);
                // 撤销接续批次后保留 Chrome。只在此隔离夹具中手动恢复首批之前的轮盘。
                before
                    .save_changes(&path, &self.wheels, &self.wheel_scenes)
                    .unwrap();
                self.replace_wheels(before.clone(), cx);
                self.select_wheel(id.clone(), cx);
                self.reload_home(cx);
            } else {
                let undo = self.home.wheel_undo.clone().unwrap();
                if case == Case::ByPurpose {
                    self.check_deferred_purposes(cx);
                }
                self.undo_retirement(&undo, cx).unwrap();
            }
            assert!(self.home.route_quick.is_none() && self.home.route_previous.is_none());
            assert_eq!(self.wheels, before);
            assert_eq!(Wheels::load(&path).unwrap(), before);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        }
        self.check_settings_cleanup_flow(&before, &request, cx);
        self.check_note_targets(&before, &request, cx);
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
    }
}
