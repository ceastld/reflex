use super::*;
use crate::execution::CommandAction;

fn old_search() -> Binding {
    let dir = local_programs()
        .unwrap()
        .join("OmniTriggerClipboard")
        .join("EaClip-0.31.1-bound");
    let mut old = settings::defaults().remove(0);
    old.message = "我的搜索".into();
    old.enabled = true;
    old.action = ActionSpec::Command(CommandAction {
        program: dir.join("eaclip-cli.exe").to_string_lossy().into_owned(),
        args: vec![
            "search-toggle".into(),
            "--host".into(),
            dir.join("cliphost-gpui.exe").to_string_lossy().into_owned(),
            "--json".into(),
        ],
        working_directory: Some(dir.to_string_lossy().into_owned()),
    });
    old
}

#[test]
fn concise_review_requires_an_exact_search_replacement() {
    let original = old_search();
    let mut next = original.clone();
    next.action = daily_search();
    let check = |after: &Binding| replacement(Some(&original), Some(after));
    assert_eq!(check(&next), Some(semver::Version::new(0, 31, 1)));
    let mut altered = next.clone();
    altered.spec.process_scope.allow = vec!["editor.exe".into()];
    assert!(check(&altered).is_none());
    let mut altered = next.clone();
    altered.message = "另一项".into();
    assert!(check(&altered).is_none());
    let mut altered = next.clone();
    altered.enabled = false;
    assert!(check(&altered).is_none());
    let ActionSpec::Plugin(reference) = &mut next.action else {
        panic!()
    };
    reference.parameters.insert("untrusted".into(), json!(true));
    assert!(check(&next).is_none());
    assert!(replacement(None, Some(&next)).is_none());
}

impl Workspace {
    /// 仅由隐藏测试窗口调用。不会探测或启动命令中的程序。
    pub(crate) fn check_search_switch(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        assert!(path.starts_with(std::env::temp_dir()));
        let previous_page = self.page;
        let before = settings::load_trigger_configuration(&path, true).unwrap();
        let mut bindings = before.bindings.clone();
        let mut sample = old_search();
        sample.spec = bindings[0].spec.clone();
        sample.context = bindings[0].context.clone();
        bindings[0] = sample.clone();
        settings::save_synced_configuration(
            &path,
            &before,
            &bindings,
            &before.excluded_applications,
        )
        .unwrap();
        self.reload_bindings(cx);
        self.open_page(Page::Home, cx);
        assert_eq!(self.triggers.bindings(), bindings);
        assert!(self.search_switch_entry(cx).is_some());
        self.test_data = true;
        assert!(self.search_switch_entry(cx).is_none());
        assert!(self.search_request(&sample, cx).is_err());
        self.test_data = false;
        self.eaclip_changing = true;
        assert!(self.search_request(&sample, cx).is_err());
        self.eaclip_changing = false;
        self.home
            .input
            .update(cx, |input, cx| input.set_text("保留的需求", cx));
        assert!(self.search_request(&sample, cx).is_err());
        self.home
            .input
            .update(cx, |input, cx| input.set_text("", cx));

        let mut stale = sample.clone();
        stale.message.push('?');
        assert!(self.search_request(&stale, cx).is_err());
        assert!(reflex::pending(&path, false).unwrap().is_none());
        self.review_search_switch(&sample, cx);
        assert!(self.search_switch_entry(cx).is_none());
        assert!(self.search_request(&sample, cx).is_err());
        assert_eq!(settings::load_from(&path).unwrap(), bindings);
        self.reload_home(cx);
        let preview = self.home.draft.as_ref().unwrap();
        assert_eq!(preview.ids, [sample.spec.id]);
        drop(self.home_review(preview, cx));
        let mut next = bindings.clone();
        next[0].action = daily_search();
        assert_eq!(preview.next, next);
        self.eaclip_changing = true;
        assert!(self.confirm_home(cx).is_err());
        self.eaclip_changing = false;
        assert_eq!(settings::load_from(&path).unwrap(), bindings);
        self.confirm_home(cx).unwrap();
        assert_eq!(settings::load_from(&path).unwrap(), next);
        assert_eq!(self.triggers.bindings(), next);
        assert!(self.search_switch_entry(cx).is_none());
        self.home.draft = reflex::pending(&path, true).unwrap();
        self.confirm_home(cx).unwrap();
        assert_eq!(settings::load_from(&path).unwrap(), bindings);
        assert_eq!(self.triggers.bindings(), bindings);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));

        let current = settings::load_trigger_configuration(&path, true).unwrap();
        settings::save_synced_configuration(
            &path,
            &current,
            &before.bindings,
            &before.excluded_applications,
        )
        .unwrap();
        self.reload_bindings(cx);
        self.open_page(previous_page, cx);
    }
}
