use super::*;
use crate::{
    settings::reflex::{self, Request},
    wheels::{WheelPosition, Wheels},
};

mod settings_notes;

impl Workspace {
    /// 接续隔离窗口的 Chrome 补位测试。已有 26 个 Chrome 格和五份普通布局。
    pub(in crate::reflex_home::direct) fn check_proposed_routes(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let original = self.wheels.clone();
        let mut before = original.clone();
        let target = &mut before.wheels[0];
        for slots in std::iter::once(&mut target.slots).chain(
            target
                .app_overrides
                .iter_mut()
                .take(4)
                .map(|app| &mut app.slots),
        ) {
            for (index, slot) in slots.iter_mut().enumerate() {
                slot.position = Some(WheelPosition {
                    ring: 0,
                    sector: index as u8,
                    sectors: 8,
                    half_step: false,
                });
            }
        }
        let id = target.id.clone();
        before
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        self.select_wheel(id.clone(), cx);
        let catalog = reflex::wheel_routes::list(&path, &id).unwrap();
        let request = Request {
            title: "轮盘直连".into(),
            base: Some(catalog["base"].as_str().unwrap().into()),
            changes: catalog["items"].as_array().unwrap().clone(),
        };
        assert_eq!(request.changes.len(), 12);
        let bindings = std::fs::read(&path).unwrap();
        let checkpoint = path.with_file_name("bindings.json.reflex-undo");
        let undo = std::fs::read(&checkpoint).unwrap();
        let stage = || reflex::stage_checked(&path, request.clone(), true, |_| panic!()).unwrap();
        let review = stage();
        assert!(review.ids.is_empty());
        assert!(review.commit(&path, self.triggers.bindings()).is_err());
        assert!(reflex::stage_checked(&path, request.clone(), true, |_| panic!()).is_err());
        self.reload_home(cx);
        let loaded = self.home.draft.as_ref().unwrap();
        let change = loaded.routes.clone().unwrap();
        drop(self.home_review(loaded, cx));
        assert!(self.try_home().is_err());
        assert!(self.confirm_home(cx).is_err());
        self.finish_route_review(&change, false, cx);
        assert!(reflex::pending(&path, false).unwrap().is_none());
        assert_eq!(Wheels::load(&path).unwrap(), before);
        stage();
        self.reload_home(cx);
        assert!(self.close_route_review(&change, true, cx).is_err());
        assert!(self.close_route_review(&change, false, cx).is_err());
        let current = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
        self.eaclip_changing = true;
        assert!(self.close_route_review(&current, true, cx).is_err());
        self.eaclip_changing = false;
        assert!(reflex::pending(&path, false).unwrap().is_some());
        assert_eq!(Wheels::load(&path).unwrap(), before);
        self.close_route_review(&current, true, cx).unwrap();
        assert!(self.home.draft.is_none());
        assert!(reflex::pending(&path, false).unwrap().is_none());
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(saved.wheels[0], current.after);
        assert_eq!(saved.wheels[0].app_overrides[4].slots.len(), 28);
        assert_eq!(saved, self.wheels);
        let last = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&last, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), before);
        assert_eq!(std::fs::read(&path).unwrap(), bindings);
        assert_eq!(std::fs::read(&checkpoint).unwrap(), undo);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
        self.check_selection_proposal(cx);
        self.check_chrome_desktop_proposal(cx);
        self.check_collection_proposal(cx);
        self.check_settings_notes_proposal(cx);
    }

    fn check_collection_proposal(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let original = self.wheels.clone();
        let mut before = original.clone();
        before.wheels[0] = routes::tests::collection_routes();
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
            changes: catalog["items"].as_array().unwrap().clone(),
        };
        assert_eq!(request.changes.len(), 11);

        // 只有收藏当前网页需要连接器。取消此预览后，同一份来源仍能核对完整方案。
        let mut selection = request.clone();
        selection
            .changes
            .retain(|item| item["wheel_route"]["action"] != Verb::SavePageLink.id());
        assert_eq!(selection.changes.len(), 10);
        reflex::stage_checked(&path, selection, true, |_| panic!()).unwrap();
        self.reload_home(cx);
        let current = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
        self.check_route_review(&current).unwrap();
        self.close_route_review(&current, false, cx).unwrap();

        reflex::stage_checked(&path, request, true, |_| panic!()).unwrap();
        self.reload_home(cx);
        let loaded = self.home.draft.as_ref().unwrap();
        let change = loaded.routes.clone().unwrap();
        drop(self.home_review(loaded, cx));
        assert!(self
            .close_route_review(&change, true, cx)
            .unwrap_err()
            .contains("连接器"));
        assert_eq!(Wheels::load(&path).unwrap(), before);
        self.browser_connector_ui.simulate_installed(true);
        self.close_route_review(&change, true, cx).unwrap();
        self.browser_connector_ui.simulate_installed(false);

        let mut expected = before.clone();
        let wheel = &mut expected.wheels[0];
        let replace = |cell: &mut crate::wheels::WheelSlot, verb: Verb| {
            cell.label = verb.wheel_label().into();
            cell.action = direct(verb);
        };
        replace(&mut wheel.slots[0], Verb::CollectCopy);
        replace(&mut wheel.slots[1], Verb::SaveSelectedLink);
        for app in &mut wheel.app_overrides {
            replace(&mut app.slots[0], Verb::CollectCopy);
            if app.process.eq_ignore_ascii_case("chrome.exe") {
                replace(&mut app.slots[1], Verb::SavePageLink);
            } else if app.process != "@desktop" {
                replace(&mut app.slots[1], Verb::SaveSelectedLink);
            }
        }
        assert_eq!(Wheels::load(&path).unwrap(), expected);
        assert_eq!(self.wheels, expected);
        assert!(self.home.draft.is_none());
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        let last = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&last, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), before);
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
    }

    fn check_chrome_desktop_proposal(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let original = self.wheels.clone();
        let mut before = original.clone();
        before.wheels[0] = routes::tests::application_routes();
        let id = before.wheels[0].id.clone();
        before
            .save_changes(&path, &original, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        self.select_wheel(id.clone(), cx);
        let catalog = reflex::wheel_routes::list(&path, &id).unwrap();
        let items = catalog["items"].as_array().unwrap();
        let request = Request {
            title: "Chrome 网页和桌面重开".into(),
            base: Some(catalog["base"].as_str().unwrap().into()),
            changes: items
                .iter()
                .filter(|item| {
                    let route = &item["wheel_route"];
                    match route["action"].as_str().unwrap() {
                        "reopen" => route["position"]["ring"] != 2,
                        "reopen-list" => route["position"]["ring"] == 2,
                        id => id.starts_with("chrome-"),
                    }
                })
                .cloned()
                .collect(),
        };
        assert_eq!(request.changes.len(), 6);
        // 仅校验本机注册，既不尝试联网安装，也不读取真实 Chrome 页面。
        assert!(reflex::stage(&path, request.clone(), true)
            .unwrap_err()
            .reason
            .contains("连接器"));
        assert!(reflex::pending(&path, false).unwrap().is_none());
        reflex::stage_checked(&path, request, true, |_| panic!()).unwrap();
        self.reload_home(cx);
        let loaded = self.home.draft.as_ref().unwrap();
        let change = loaded.routes.clone().unwrap();
        drop(self.home_review(loaded, cx));
        assert!(self.close_route_review(&change, true, cx).is_err());
        self.browser_connector_ui.simulate_installed(true);
        self.eaclip_changing = true;
        assert!(self.close_route_review(&change, true, cx).is_err());
        self.eaclip_changing = false;
        assert_eq!(Wheels::load(&path).unwrap(), before);
        self.close_route_review(&change, true, cx).unwrap();
        self.browser_connector_ui.simulate_installed(false);
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(saved.wheels[0], change.after);
        let desktop = &saved.wheels[0]
            .override_for_process(Some("@desktop"))
            .unwrap()
            .slots;
        assert_eq!(desktop[4].action, direct(Verb::Reopen));
        assert_eq!(desktop[5].action, direct(Verb::ReopenList));
        assert_eq!(desktop[5].label, "重开列表");
        let last = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&last, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), before);
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
    }

    fn check_selection_proposal(&mut self, cx: &mut Context<Self>) {
        use crate::reflex_home::direct::tests::{menu, slot};
        use routes::Route;
        let path = settings::path();
        let original = self.wheels.clone();
        let mut before = original.clone();
        let source = &mut before.wheels[0];
        let id = source.id.clone();
        let old = |label: &str, sector: u8| {
            let mut command = menu();
            command.command.args[0] =
                command.command.args[0].replace("12345678", &format!("1000000{sector}"));
            let mut item = slot(label, ActionSpec::External(command));
            item.position = Some(WheelPosition {
                ring: 0,
                sector,
                sectors: 8,
                half_step: false,
            });
            item
        };
        let items = vec![old("搜索选中", 0), old("打开网页", 1), old("书签菜单", 2)];
        source.slots.clone_from(&items);
        for app in &mut source.app_overrides {
            if app.process.eq_ignore_ascii_case("chrome.exe") {
                app.slots = vec![items[0].clone()];
            } else {
                app.slots.clone_from(&items);
            }
        }
        before
            .save_changes(&path, &original, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        self.select_wheel(id.clone(), cx);
        let catalog = reflex::wheel_routes::list(&path, &id).unwrap();
        let request = Request {
            title: "搜索、网址、书签".into(),
            base: Some(catalog["base"].as_str().unwrap().into()),
            changes: catalog["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["wheel_route"]["operation"] == "replace")
                .cloned()
                .collect(),
        };
        assert_eq!(request.changes.len(), 16);
        let mut local = request.clone();
        local
            .changes
            .retain(|item| item["wheel_route"]["action"] != "bookmarks");
        reflex::stage(&path, local, true).unwrap();
        self.reload_home(cx);
        self.eaclip_changing = true;
        let current = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
        assert_eq!(current.rows.len(), 11);
        assert!(self.check_route_review(&current).is_ok());
        self.close_route_review(&current, false, cx).unwrap();
        reflex::stage_checked(&path, request, true, |_| panic!()).unwrap();
        self.reload_home(cx);
        let loaded = self.home.draft.as_ref().unwrap();
        let change = loaded.routes.clone().unwrap();
        drop(self.home_review(loaded, cx));
        assert!(self.close_route_review(&change, true, cx).is_err());
        assert_eq!(Wheels::load(&path).unwrap(), before);
        self.eaclip_changing = false;
        self.close_route_review(&change, true, cx).unwrap();
        let saved = Wheels::load(&path).unwrap();
        assert_eq!(
            saved.wheels[0].slots[0].action,
            Route::SearchPrefix.action().unwrap()
        );
        assert_eq!(
            saved.wheels[0].slots[1].action,
            Route::OpenLinks.action().unwrap()
        );
        assert_eq!(saved.wheels[0].slots[2].action, direct(Verb::Bookmarks));
        assert_eq!(saved.wheels[0].app_overrides[4].slots.len(), 1);
        assert_eq!(saved.wheels[0], change.after);
        let last = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&last, cx).unwrap();
        assert_eq!(Wheels::load(&path).unwrap(), before);
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
    }
}
