use super::*;
use crate::{
    settings::reflex::{self, Request},
    wheels::{WheelPosition, Wheels},
};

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
    }
}
