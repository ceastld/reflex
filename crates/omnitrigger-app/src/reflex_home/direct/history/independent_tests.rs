use super::*;
use crate::reflex_home::direct::tests::{clipboard, menu, plugin, slot, wheel};
use serde_json::json;

#[test]
fn either_order_leaves_an_independent_route_for_the_other_action() {
    let old = clipboard(json!({}));
    for (first, first_index, second) in [
        (Verb::ClipToggle, 0, Verb::FileMenu),
        (Verb::FileMenu, 1, Verb::ClipToggle),
    ] {
        let mut live = wheel(&old);
        let mut expected = live.clone();
        let mut one = Choice::new(Plan::independent(&live).unwrap(), None);
        one.choose_pairs(Some(first));
        assert!(one.paired_layouts().is_none());
        one.apply(&mut live, Some(&old)).unwrap();
        expected.slots[first_index].action = plugin(first);
        assert_eq!(live, expected);

        let mut two = Choice::new(Plan::independent(&live).unwrap(), None);
        assert_eq!(two.counts(), (0, 0));
        assert_eq!(two.plan.original.is_some(), second == Verb::ClipToggle);
        two.rows[0].toggle(first);
        assert_eq!(two.counts(), (0, 0));
        two.rows[0].toggle(second);
        two.apply(&mut live, two.plan.original.as_ref()).unwrap();
        expected.slots[1 - first_index].action = plugin(second);
        assert_eq!(live, expected);
        assert!(Plan::independent(&live).is_none());
    }
}

#[test]
fn menu_is_independent_of_ambiguous_or_ineligible_clipboard_actions() {
    for input in [
        json!({"profile":"script-test"}),
        json!(null),
        json!({"dataRoot":"b"}),
    ] {
        let mut source = wheel(&clipboard(input));
        source
            .slots
            .push(slot("剪贴板", clipboard(json!({"dataRoot":"a"}))));
        let mut before = source.clone();
        let plan = Plan::independent(&source).unwrap();
        assert_eq!((plan.clips, plan.menus), (0, 1));
        assert!(plan.original.is_none());
        plan.apply(&mut source, None, |_| true).unwrap();
        before.slots[1].action = plugin(Verb::FileMenu);
        assert_eq!(source, before);
        assert!(Plan::independent(&source).is_none());
    }
    let mut source = wheel(&plugin(Verb::ClipToggle));
    let mut ambiguous = menu();
    ambiguous.command.args[0] = ambiguous.command.args[0].replace("12345678", "87654321");
    source
        .slots
        .push(slot("文件菜单", ActionSpec::External(ambiguous)));
    assert!(Plan::independent(&source).is_none());
}

#[test]
fn resetting_to_ordinary_pairs_clears_singletons_and_scenes() {
    let old = clipboard(json!({}));
    let mut source = wheel(&old);
    source.copy_layout_to_application(None, "one.exe").unwrap();
    source.app_overrides[0].slots.remove(1);
    let mut scene = source.slots[1].clone();
    scene.scene = Some("work".into());
    source.slots.push(scene);
    let mut choice = Choice::new(Plan::independent(&source).unwrap(), None);
    choice.rows[1].toggle(Verb::ClipToggle);
    choice.rows[2].toggle(Verb::FileMenu);
    assert_eq!(choice.counts(), (2, 2));
    choice.choose_pairs(Some(Verb::FileMenu));
    assert_eq!(choice.counts(), (0, 1));
    let mut expected = source.clone();
    expected.slots[1].action = plugin(Verb::FileMenu);
    choice.apply(&mut source, Some(&old)).unwrap();
    assert_eq!(source, expected);
}

impl Workspace {
    pub(in crate::reflex_home::direct) fn check_independent_routes(
        &mut self,
        old: &ActionSpec,
        cx: &mut Context<Self>,
    ) {
        let path = settings::path();
        let previous = self.page;
        self.page = crate::Page::Home;
        let mut before = self.wheels.clone();
        before.wheels[0] = wheel(old);
        before
            .save_changes(&path, &self.wheels, &self.wheel_scenes)
            .unwrap();
        self.replace_wheels(before.clone(), cx);
        let original = self.triggers.bindings().to_vec();
        let mut no_clip = original.clone();
        no_clip[0].enabled = false;
        let write_bindings = |bindings: &[settings::Binding]| {
            let prior = settings::load_trigger_configuration(&path, true).unwrap();
            settings::save_synced_configuration(
                &path,
                &prior,
                bindings,
                &prior.excluded_applications,
            )
            .unwrap();
        };
        write_bindings(&no_clip);
        self.triggers.replace_bindings(no_clip.clone());
        let source = &before.wheels[0];
        assert!(!self.has_clip_shortcut());
        let empty = Rc::new(self.history_choice(self.remaining_history(source).unwrap(), None));
        assert_eq!(empty.counts(), (0, 0));
        self.home.wheel_batch = Some(Review::History(empty.clone()));
        self.edit_history_choice(&empty, |c| c.rows[0].toggle(Verb::ClipToggle), cx);
        self.edit_history_choice(&empty, |c| c.rows[0].toggle(Verb::FileMenu), cx);
        assert!(self.save_direct_wheel(&empty, cx).is_err());
        let Some(Review::History(only_clip)) = &self.home.wheel_batch else {
            panic!()
        };
        let only_clip = only_clip.clone();
        assert_eq!(only_clip.counts(), (1, 0));
        let mut inactive = no_clip.clone();
        inactive[1].enabled = false;
        self.triggers.replace_bindings(inactive);
        assert!(self.remaining_history(source).is_none());
        assert!(self.save_direct_wheel(&only_clip, cx).is_err());
        self.triggers.replace_bindings(no_clip.clone());
        self.save_direct_wheel(&only_clip, cx).unwrap();
        let mut one = before.clone();
        one.wheels[0].slots[0].action = plugin(Verb::ClipToggle);
        assert_eq!(crate::Wheels::load(&path).unwrap(), one);
        let first = self.home.wheel_undo.clone().unwrap();
        assert!(self.undo_retirement_entry(cx).is_some());
        self.test_data = true;
        assert!(self.remaining_history(&one.wheels[0]).is_none());
        self.test_data = false;
        let mut next = self.history_choice(self.remaining_history(&one.wheels[0]).unwrap(), None);
        assert_eq!(next.counts(), (0, 0));
        next.rows[0].toggle(Verb::FileMenu);
        let next = Rc::new(next);
        self.home.wheel_batch = Some(Review::History(next.clone()));
        drop(self.history_review(&next, cx));
        self.eaclip_changing = true;
        assert!(self.save_direct_wheel(&next, cx).is_err());
        self.eaclip_changing = false;
        assert!(Rc::ptr_eq(&first, self.home.wheel_undo.as_ref().unwrap()));
        self.save_direct_wheel(&next, cx).unwrap();
        assert!(self.remaining_history(&self.wheels.wheels[0]).is_none());
        assert!(self.undo_retirement(&first, cx).is_err());
        let latest = self.home.wheel_undo.clone().unwrap();
        self.undo_retirement(&latest, cx).unwrap();
        assert_eq!(crate::Wheels::load(&path).unwrap(), one);
        assert_eq!(self.wheels, one);
        assert_eq!(settings::load_from(&path).unwrap(), no_clip);
        write_bindings(&original);
        self.triggers.replace_bindings(original);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
        self.page = previous;
    }
}
