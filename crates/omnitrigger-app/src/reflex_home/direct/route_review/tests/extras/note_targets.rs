use super::*;
use std::collections::BTreeMap;
use Verb::{NewNote, OpenFavorites, SearchFavorites};

fn notes(change: &Change, picks: &Picks) -> BTreeMap<String, (Route, bool)> {
    let rows = change.effective_rows(picks);
    let extra = picks.effective_extras().unwrap_or_default();
    rows.iter()
        .enumerate()
        .map(|(i, row)| (row, !picks.skipped.contains(&i)))
        .chain(
            extra
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| (row, extra.selected.contains(&i))),
        )
        .filter(|(row, _)| row.label == "云笔记")
        .map(|(row, checked)| {
            (
                row.process.clone().unwrap_or_default(),
                (row.route, checked),
            )
        })
        .collect()
}

fn saved(before: &Wheels, clear: bool, resumed: bool) -> Wheels {
    let mut after = expected(before, Case::Quick);
    let wheel = &mut after.wheels[0];
    let set = |slot: &mut crate::wheels::WheelSlot, verb: Verb| {
        slot.label = verb.wheel_label().into();
        slot.action = direct(verb);
    };
    // 六布局夹具中，前四个布局的第六格原为云笔记。Code 保留默认的打开收藏。
    set(&mut wheel.slots[5], SearchFavorites);
    set(&mut wheel.app_overrides[1].slots[5], SearchFavorites);
    let chrome = &mut wheel.app_overrides[0].slots[5];
    if resumed {
        set(chrome, NewNote);
    } else {
        chrome.clone_from(&before.wheels[0].app_overrides[0].slots[5]);
    }
    if clear {
        for slots in std::iter::once(&mut wheel.slots)
            .chain(wheel.app_overrides.iter_mut().map(|app| &mut app.slots))
        {
            slots.remove(4);
        }
    }
    after
}

impl Workspace {
    fn pick_note_targets(&mut self, change: &Rc<Change>, cx: &mut Context<Self>) {
        let scope = |view: &mut Self, process, cx: &mut Context<Self>| {
            view.quick_route_review(change, &view.home.route_picks.clone(), process, cx);
        };
        let all = self.home.route_picks.clone();
        assert_eq!(all.all_selected(&change.rows).len(), 22);
        scope(self, Some(Some("Chrome.EXE")), cx);
        let chrome = self.home.route_picks.clone();
        self.set_quick_note_target(change, &chrome, OpenFavorites, NewNote, cx);
        let changed = self.home.route_picks.clone();
        self.set_quick_note_target(change, &chrome, NewNote, SearchFavorites, cx);
        self.finish_route_review(change, &chrome, true, cx);
        assert_eq!(self.home.route_picks, changed);

        scope(self, Some(Some("Code.exe")), cx);
        self.toggle_quick_group(
            change,
            &self.home.route_picks.clone(),
            "云笔记",
            Route::EaClip(OpenFavorites),
            cx,
        );
        let off = self.home.route_picks.clone();
        self.set_quick_note_target(change, &off, OpenFavorites, NewNote, cx);
        assert_eq!(self.home.route_picks, off);
        scope(self, None, cx);
        self.set_quick_note_target(
            change,
            &self.home.route_picks.clone(),
            OpenFavorites,
            SearchFavorites,
            cx,
        );
        assert_eq!(
            notes(change, &self.home.route_picks),
            BTreeMap::from([
                (String::new(), (Route::EaClip(SearchFavorites), true)),
                ("Chrome.EXE".into(), (Route::EaClip(NewNote), true)),
                ("@desktop".into(), (Route::EaClip(SearchFavorites), true)),
                ("Code.exe".into(), (Route::EaClip(OpenFavorites), false)),
            ])
        );
        drop(self.route_review("核对轮盘直连", change, cx));
        // 重新勾选仍为打开收藏的 Code，随后仅暂缓已改为新建笔记的 Chrome。
        self.toggle_quick_group(
            change,
            &self.home.route_picks.clone(),
            "云笔记",
            Route::EaClip(OpenFavorites),
            cx,
        );
        let full = self.home.route_picks.clone();
        self.set_quick_note_target(change, &full, SearchFavorites, Verb::FileMenu, cx);
        assert_eq!(self.home.route_picks, full);
        if let Some(extra) = full.effective_extras() {
            self.leave_quick_routes(change, &full, false, cx);
            let detail = self.home.route_picks.clone();
            let index = |verb| {
                extra
                    .rows
                    .iter()
                    .position(|r| r.route == Route::EaClip(verb))
                    .unwrap()
            };
            // 原来同属打开收藏，改过用途后不能混在同一组批量操作。
            self.toggle_route_extras(
                change,
                &detail,
                &[index(NewNote), index(SearchFavorites)],
                cx,
            );
            assert_eq!(self.home.route_picks, detail);
            self.toggle_route_extras(change, &detail, &[index(NewNote)], cx);
        } else {
            self.toggle_quick_group(change, &full, "云笔记", Route::EaClip(NewNote), cx);
        }
        let picked = self.home.route_picks.clone();
        assert_eq!(picked.all_selected(&change.rows).len(), 21);
        assert_eq!(
            notes(change, &picked)["Chrome.EXE"],
            (Route::EaClip(NewNote), false)
        );
        assert_eq!(
            notes(change, &picked)["Code.exe"],
            (Route::EaClip(OpenFavorites), true)
        );
    }

    pub(super) fn check_note_targets(
        &mut self,
        before: &Wheels,
        request: &Request,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let bindings = std::fs::read(&path).unwrap();
        for clear in [false, true] {
            self.browser_connector_ui.simulate_installed(true);
            if clear {
                // 本机预选的四个云笔记都在原行，一起清空设置菜单。
                self.reload_home(cx);
                let entry = super::local::remaining(self, before);
                let change = super::local::open(self, &entry, cx);
                self.pick_note_targets(&change, cx);
                self.open_settings_cleanup(&change, &self.home.route_picks.clone(), cx);
                let empty = self.home.settings_cleanup.clone().unwrap();
                assert_eq!((empty.targets.len(), empty.others), (6, 15));
                self.toggle_settings_cleanup(&change, &empty, None, cx);
                self.include_cleanup_replacements(
                    &change,
                    &self.home.settings_cleanup.clone().unwrap(),
                    cx,
                );
                let both = self.home.settings_cleanup.clone().unwrap();
                drop(self.route_review("核对轮盘直连", &change, cx));
                self.set_quick_note_target(
                    &change,
                    &self.home.route_picks.clone(),
                    SearchFavorites,
                    NewNote,
                    cx,
                );
                self.finish_settings_cleanup(&change, &both, true, cx);
            } else {
                // 待确认方案只有 11 个原行，四个云笔记都来自补选。
                reflex::stage_checked(&path, request.clone(), true, |_| panic!()).unwrap();
                let pending = path.with_file_name("bindings.json.reflex-review");
                let bytes = std::fs::read(&pending).unwrap();
                self.reload_home(cx);
                let change = self.home.draft.as_ref().unwrap().routes.clone().unwrap();
                self.quick_route_review(&change, &self.home.route_picks.clone(), None, cx);
                self.pick_note_targets(&change, cx);
                let picked = self.home.route_picks.clone();
                assert!(self.home.route_previous.is_none());
                self.reload_home(cx);
                let current = self.home.draft.as_ref().unwrap();
                drop(self.home_review(current, cx));
                let active = current.routes.clone().unwrap();
                let detail = self.home.route_picks.clone();
                assert_eq!(detail, picked);
                self.set_quick_note_target(&change, &detail, SearchFavorites, NewNote, cx);
                self.finish_route_review(&change, &detail, true, cx);
                assert_eq!(std::fs::read(&pending).unwrap(), bytes);
                assert_eq!(Wheels::load(&path).unwrap(), *before);
                self.finish_route_review(&active, &detail, true, cx);
            }
            self.browser_connector_ui.simulate_installed(false);
            let first = saved(before, clear, false);
            assert_eq!(Wheels::load(&path).unwrap(), first);
            assert_eq!(self.wheels, first);
            assert!(reflex::pending(&path, false).unwrap().is_none());
            let remaining = self.home.route_continue.clone().unwrap();
            // 按本机默认值重建会得到打开收藏，首页只应显示保留既有选择的接续入口。
            let fresh = super::local::remaining(self, &first);
            assert_eq!(fresh.change.rows[0].route, Route::EaClip(OpenFavorites));
            assert!(remaining.same_batch(&fresh));
            let change = super::local::open(self, &remaining, cx);
            assert_eq!(change.rows.len(), 1);
            let picks = self.home.route_picks.clone();
            assert_eq!(
                notes(&change, &picks)["Chrome.EXE"],
                (Route::EaClip(NewNote), true)
            );
            if clear {
                self.leave_quick_routes(&change, &picks, true, cx);
            } else {
                self.finish_route_review(&change, &picks, true, cx);
                assert_eq!(Wheels::load(&path).unwrap(), saved(before, false, true));
            }
            let undo = self.home.wheel_undo.clone().unwrap();
            self.undo_retirement(&undo, cx).unwrap();
            if !clear {
                // 撤销只恢复刚才接续的单格。本轮隔离测试手动恢复最初夹具。
                assert_eq!(Wheels::load(&path).unwrap(), first);
                before
                    .save_changes(&path, &first, &self.wheel_scenes)
                    .unwrap();
                self.replace_wheels(before.clone(), cx);
                self.select_wheel(before.wheels[0].id.clone(), cx);
            }
            assert_eq!(Wheels::load(&path).unwrap(), *before);
            assert_eq!(std::fs::read(&path).unwrap(), bindings);
            assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        }
    }
}
