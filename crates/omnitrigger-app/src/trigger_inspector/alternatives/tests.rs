use super::*;
use crate::plugins::PluginActionRef;

impl Workspace {
    /// 仅由 isolated_extension_ui 的无监听临时配置调用。
    pub(crate) fn check_eaclip_alternatives(&mut self, cx: &mut Context<Self>) {
        let path = settings::path();
        let previous = settings::load_trigger_configuration(&path, true).unwrap();
        let mut original = previous.bindings.clone();
        let menu = PluginActionRef::eaclip(Verb::FileMenu);
        let mut layer = settings::defaults().remove(0);
        layer.spec = self
            .plugins
            .default_trigger(&menu, self.triggers.allocate_id().unwrap())
            .unwrap();
        layer.spec.held.push(Button::Key(0x45));
        layer.spec.activation = Activation::Press(Button::Key(0x4a));
        layer.message = "按词移动".into();
        original.push(layer);
        settings::save_synced_configuration(
            &path,
            &previous,
            &original,
            &previous.excluded_applications,
        )
        .unwrap();
        self.reload_bindings(cx);
        assert_eq!(self.triggers.bindings(), original);
        self.choose_plugin_action(menu.clone(), "资源管理器文件菜单".to_owned(), cx);
        let default = self.pending.clone().unwrap();
        assert!(self.conflict.is_some());
        drop(self.render_captured(&default, cx));
        let rendered = || {
            self.eaclip_alternatives
                .0
                .borrow()
                .clone()
                .expect("冲突页须渲染备选")
        };
        let first = rendered();
        assert_eq!(first.letters, b"MT");
        drop(self.render_captured(&default, cx));
        assert!(Rc::ptr_eq(&first, &rendered()));

        // 从上一次渲染残留的点击不能覆盖刚编辑的范围、动作或最新绑定。
        let mut local = default.clone();
        local.process_scope.allow = vec!["explorer.exe".into()];
        self.pending = Some(local.clone());
        self.fill_alternative(&first, b'M', cx);
        assert_eq!(self.pending.as_ref(), Some(&local));
        assert!(self.check_draft_trigger(&local, None).is_err());
        let offer = self.alternative_offer(&local).unwrap();
        self.draft_action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
        self.fill_alternative(&offer, b'M', cx);
        assert_eq!(self.pending.as_ref(), Some(&local));
        self.draft_action = ActionSpec::Plugin(menu.clone());

        let mut newer = original.clone();
        let mut occupied = settings::defaults().remove(0);
        occupied.spec.id = self.triggers.allocate_id().unwrap();
        occupied.spec.process_scope = local.process_scope.clone();
        occupied.spec.activation = Activation::Press(Button::Key(0x4d));
        newer.push(occupied);
        self.triggers.replace_bindings(newer.clone());
        self.fill_alternative(&offer, b'M', cx);
        assert_eq!(self.pending.as_ref(), Some(&local));
        assert!(!self
            .alternative_offer(&local)
            .unwrap()
            .letters
            .contains(&b'M'));
        self.triggers.replace_bindings(original.clone());
        let fresh = self.alternative_offer(&local).unwrap();
        self.fill_alternative(&offer, b'M', cx);
        self.fill_alternative(&fresh, b'W', cx);
        assert_eq!(self.pending.as_ref(), Some(&local));

        self.fill_alternative(&fresh, b'M', cx);
        local.activation = Activation::Press(Button::Key(0x4d));
        assert_eq!(self.pending.as_ref(), Some(&local));
        assert!(self.alternative_offer(&local).is_none());
        assert!(self.conflict.is_none());
        assert_eq!(settings::load_from(&path).unwrap(), original);
        assert_eq!(self.triggers.bindings(), original);
        // 在填入与添加之间若有其他触发器抢先占用，保存也必须拒绝。
        self.triggers.replace_bindings(newer);
        self.save(cx);
        assert!(self.conflict.is_some());
        assert_eq!(self.pending.as_ref(), Some(&local));
        assert_eq!(settings::load_from(&path).unwrap(), original);
        self.triggers.replace_bindings(original.clone());
        self.save(cx);
        assert!(self.pending.is_none(), "{:?}", self.error);
        let saved = settings::load_from(&path).unwrap();
        assert_eq!(saved.len(), original.len() + 1);
        assert_eq!(&saved[..original.len()], original);
        let added = saved.last().unwrap();
        assert_eq!(added.spec, local);
        assert_eq!(added.message, "资源管理器文件菜单");
        assert_eq!(added.action, ActionSpec::Plugin(menu));
        assert!(added.enabled);
        assert!(!self.executor.is_plugin_running(crate::eaclip::ID));
    }
}
