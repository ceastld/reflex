use super::*;

fn note_for(process: Option<&str>) -> Option<Verb> {
    match process {
        None | Some("Code.exe") => Some(Verb::NewNote),
        Some("Chrome.EXE") => Some(Verb::SearchFavorites),
        Some("@desktop") => Some(Verb::OpenFavorites),
        _ => None,
    }
}

fn expected(before: &Wheels, with_notes: bool, keep_page: bool) -> Wheels {
    let mut saved = before.clone();
    let wheel = &mut saved.wheels[0];
    for (process, slots) in std::iter::once((None, &mut wheel.slots)).chain(
        wheel
            .app_overrides
            .iter_mut()
            .map(|app| (Some(app.process.as_str()), &mut app.slots)),
    ) {
        slots[0].action = ActionSpec::EditWheel {};
        slots[0].label = "编辑轮盘".into();
        if let Some(verb) = note_for(process).filter(|_| with_notes) {
            slots[1].action = direct(verb);
            slots[1].label = verb.wheel_label().into();
        }
        if with_notes && process == Some("@desktop") {
            slots
                .retain(|slot| slot.label != "贴边隐藏" && (keep_page || slot.label != "网页收藏"));
        }
    }
    saved
}

impl Workspace {
    pub(super) fn check_settings_notes_proposal(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let bindings = std::fs::read(&path).unwrap();
        let original = self.wheels.clone();
        let mut before = original.clone();
        before.wheels[0] = routes::tests::settings_and_notes();
        let desktop = &mut before.wheels[0].app_overrides[1];
        assert_eq!(desktop.process, "@desktop");
        for (sector, label) in [(1, "贴边隐藏"), (3, "网页收藏")] {
            let mut entry = desktop.slots[0].clone();
            let ActionSpec::External(call) = &mut entry.action else {
                panic!()
            };
            call.command.args[0] =
                format!("quicker:runaction:12345678-1234-4abc-8def-0123456789f{sector}");
            call.disabled_reason = (sector == 1).then(|| "已停用".into());
            entry.label = label.into();
            entry.position = Some(WheelPosition {
                ring: 1,
                sector,
                sectors: 16,
                half_step: false,
            });
            desktop.slots.push(entry);
        }
        let id = before.wheels[0].id.clone();
        before
            .save_changes(&path, &original, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        self.select_wheel(id.clone(), cx);

        for (with_notes, keep_page) in [(false, false), (true, true), (true, false)] {
            let catalog = reflex::wheel_routes::list(&path, &id).unwrap();
            let items = catalog["items"].as_array().unwrap();
            assert_eq!(items.len(), 18);
            let mut request = Request {
                title: "编辑轮盘和本机笔记".into(),
                base: Some(catalog["base"].as_str().unwrap().into()),
                changes: items
                    .iter()
                    .filter(|item| {
                        let route = &item["wheel_route"];
                        route["action"] == "edit-wheel"
                            || (with_notes
                                && note_for(route["process"].as_str())
                                    .is_some_and(|verb| route["action"] == verb.id()))
                    })
                    .cloned()
                    .collect(),
            };
            assert_eq!(request.changes.len(), if with_notes { 10 } else { 6 });
            if with_notes {
                let cleanup = reflex::wheel_routes::cleanup(&path, &id).unwrap();
                assert_eq!(cleanup["base"], catalog["base"]);
                assert_eq!(cleanup["items"].as_array().unwrap().len(), 2);
                request
                    .changes
                    .extend_from_slice(cleanup["items"].as_array().unwrap());
                reflex::stage_checked(&path, request, true, |_| panic!()).unwrap();
            } else {
                reflex::stage(&path, request, true).unwrap();
            }
            self.reload_home(cx);
            let previous = self.plugin_settings_error.replace("插件未就绪".into());
            let loaded = self.home.draft.as_ref().unwrap();
            let change = loaded.routes.clone().unwrap();
            assert_eq!(
                change.counts(),
                if with_notes { (10, 0, 2) } else { (6, 0, 0) }
            );
            drop(self.home_review(loaded, cx));
            if keep_page {
                // 只清空已停用格，保留其后的网页格及原方位。
                let page = change
                    .rows
                    .iter()
                    .position(|row| row.route == routes::Route::ClearDesktopPage)
                    .unwrap();
                let picks = self.home.route_picks.clone();
                self.toggle_routes(&change, &picks, &[page], cx);
                assert!(self.home.route_picks.skipped.contains(&page));
            }
            if with_notes {
                assert!(self
                    .close_route_review(&change, true, cx)
                    .unwrap_err()
                    .contains("插件未就绪"));
                assert_eq!(Wheels::load(&path).unwrap(), before);
                assert_eq!(self.wheels, before);
                self.plugin_settings_error = None;
            }
            // 只替换设置菜单时，已有的文件菜单和剪贴板不应导致检查插件。
            self.close_route_review(&change, true, cx).unwrap();
            self.plugin_settings_error = previous;
            assert_eq!(
                Wheels::load(&path).unwrap(),
                expected(&before, with_notes, keep_page)
            );
            assert!(self.home.draft.is_none());
            assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
            if with_notes {
                self.check_migrated_layouts(cx);
            }
            let last = self.home.wheel_undo.clone().unwrap();
            self.undo_retirement(&last, cx).unwrap();
            assert_eq!(Wheels::load(&path).unwrap(), before);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
        }
        original
            .save_changes(&path, &before, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(original, cx);
        self.select_wheel(id, cx);
    }
}
