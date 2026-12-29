use super::*;
use crate::{hit_route, wheel_scenes::WheelSlotKey, HitSource, Page};

impl Workspace {
    pub(super) fn check_history_cells(
        &mut self,
        before: &Wheels,
        pending: bool,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let wheel = &before.wheels[0];
        let hits = std::mem::take(&mut self.hits);
        let count = self.manual_run_count;
        let ids = std::mem::take(&mut self.wheel_runtime_ids);
        self.open_page(Page::Home, cx);
        assert_eq!(self.home.draft.is_some(), pending);

        // 两个格在各布局同名同方位。已有方案中 Chrome 选区是原行，桌面网页是补选。
        for (app, index, verb) in [(0, 0, Verb::CollectSelection), (1, 1, Verb::SaveTypedLink)] {
            let layout = &wheel.app_overrides[app];
            let process = Some(layout.process.as_str());
            let slot = &layout.slots[index];
            let id = self.triggers.allocate_id().unwrap();
            let key = WheelSlotKey::new(wheel, process, index);
            self.wheel_runtime_ids.insert(key, id);
            let mut changed = slot.clone();
            changed.position.as_mut().unwrap().half_step ^= true;
            assert!(self.history_cell(id, &wheel.name, &changed).is_none());
            changed = slot.clone();
            let ActionSpec::External(call) = &mut changed.action else {
                panic!()
            };
            call.command.program = r"C:\Other\QuickerStarter.exe".into();
            assert!(self.history_cell(id, &wheel.name, &changed).is_none());
            let cell = self.history_cell(id, &wheel.name, slot).unwrap();
            self.record_action_hit(
                Vec::new(),
                format!("{} · {}", wheel.name, slot.label),
                HitSource::Wheel,
                hit_route::Route::for_action(&slot.action, false),
                Some(cell.clone()),
            );
            self.open_page(Page::History, cx);
            let hit = self.hits.front().unwrap();
            assert_eq!(hit.route.label(), Some("Quicker"));
            assert!(hit.matches_search(if app == 0 { "chrome.exe" } else { "桌面" }));
            assert!(!hit.matches_search(if app == 0 { "桌面" } else { "chrome.exe" }));
            assert!(Rc::ptr_eq(hit.cell.as_ref().unwrap(), &cell));
            drop(self.render_history(cx));
            self.review_hit_cell(&cell, cx);
            assert_eq!(self.page, Page::Home);
            assert!(self.home.route_previous.is_some());
            assert_eq!(self.home.route_filter.layout(), Some(process));
            let change = self.active_routes().unwrap().clone();
            assert_eq!(change.before, *wheel);
            assert_eq!(change.rows.len(), if pending { 11 } else { 22 });
            assert_eq!(self.active_local().is_some(), !pending);
            let check = |picks: &Picks| {
                let effective = change.effective_rows(picks);
                let rows = picks.all_selected(&effective);
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].process.as_deref(), process);
                assert_eq!(rows[0].label, slot.label);
                assert_eq!(Some(rows[0].position), slot.position);
                assert_eq!(rows[0].route, Route::EaClip(verb));
            };
            let focused = self.home.route_picks.clone();
            check(&focused);
            self.quick_route_review(&change, &focused, None, cx);
            assert_eq!(self.home.route_filter.layout(), None);
            let all = self.home.route_picks.clone();
            check(&all);
            self.leave_quick_routes(&change, &focused, true, cx);
            assert!(Rc::ptr_eq(&self.home.route_picks, &all));
            self.leave_quick_routes(&change, &all, true, cx);
            assert!(self.home.route_previous.is_none());
            assert_eq!(*self.home.route_picks, Picks::default());

            // 历史中的这条记录已被淘汰，旧按钮不能重新进入核对页。
            self.open_page(Page::History, cx);
            self.hits.pop_front();
            self.review_hit_cell(&cell, cx);
            assert!(self.home.route_previous.is_none());
            assert!(self.home.wheel_batch.is_none());
            self.open_page(Page::Home, cx);
            assert_eq!(self.home.draft.is_some(), pending);
        }
        if pending {
            let change = self.active_routes().unwrap().clone();
            self.quick_route_review(&change, &self.home.route_picks.clone(), None, cx);
            self.set_quick_note_target(
                &change,
                &self.home.route_picks.clone(),
                Verb::OpenFavorites,
                Verb::SearchFavorites,
                cx,
            );
            self.leave_quick_routes(&change, &self.home.route_picks.clone(), false, cx);
            let previous = self.home.route_picks.clone();
            let slot = &wheel.slots[5];
            let id = self.triggers.allocate_id().unwrap();
            self.wheel_runtime_ids
                .insert(WheelSlotKey::new(wheel, None, 5), id);
            let cell = self.history_cell(id, &wheel.name, slot).unwrap();
            self.record_unsubmitted_cell(slot, slot.label.clone(), Some(cell.clone()));
            self.open_page(Page::History, cx);
            self.review_hit_cell(&cell, cx);
            let focused = self.home.route_picks.clone();
            let selected = focused.all_selected(&change.rows);
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].route, Route::EaClip(Verb::SearchFavorites));
            let current = self.active_routes().unwrap().clone();
            self.leave_quick_routes(&current, &focused, true, cx);
            assert_eq!(self.home.route_picks, previous);
            self.home.route_picks = Default::default();
        }
        self.hits = hits;
        self.manual_run_count = count;
        self.wheel_runtime_ids = ids;
        assert_eq!(self.wheels, *before);
        assert_eq!(Wheels::load(&path).unwrap(), *before);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
    }
}
