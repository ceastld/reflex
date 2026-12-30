use super::*;
use crate::eaclip::{HISTORY_VERBS, ID, WHEEL_VERBS};
use crate::{ActionSpec, PRESETS};
use std::path::Path;

impl Workspace {
    // isolated_extension_ui 的临时工作区。只注入录制结果，不安装监听或调用动作。
    pub(crate) fn check_eaclip_recording(&mut self, config: &Path, cx: &mut Context<Self>) {
        assert_eq!(settings::path(), config);
        assert!(self.backend.is_none() && !self.listen);
        self.clear_pending();
        self.reload_home(cx);
        self.plugins
            .simulate_eaclip_install(Ok(semver::Version::new(0, 34, 17)));
        self.browser_connector_ui.simulate_installed(true);
        let original = settings::defaults().remove(0);
        self.triggers.replace_bindings(vec![original.clone()]);
        self.select(original.spec.id, cx);
        let menu = Verb::FileMenu;
        let ready = Listener::Listening;
        let mut mouse = settings::defaults().remove(1).spec;
        // 快搜推荐的是现成组合，不需要启动监听或执行动作。
        let keys = "CapsLock+M";
        self.open_eaclip_preset(menu, keys, cx);
        let preset = self
            .pending
            .clone()
            .unwrap_or_else(|| panic!("{:?}", self.error));
        assert_eq!(self.eaclip_recorded_draft, Some((preset.id, menu)));
        assert_eq!(
            preset,
            crate::eaclip::shortcuts::preset(menu, preset.id).unwrap()
        );
        assert_eq!(
            self.draft_action,
            ActionSpec::Plugin(PluginActionRef::eaclip(menu))
        );
        assert!(self.conflict.is_none() && !self.recording);
        assert_eq!(self.triggers.bindings(), std::slice::from_ref(&original));
        self.open_eaclip_preset(Verb::ClipToggle, "Ctrl+Shift+Q", cx);
        assert_eq!(self.pending.as_ref(), Some(&preset));
        self.discard_pending(cx);
        self.select(original.spec.id, cx);
        // 快搜显示后已有新绑定占用同一按键，或收到别的动作的旧推荐。
        let mut occupied = original.clone();
        occupied.spec = preset;
        self.triggers
            .replace_bindings(vec![original.clone(), occupied]);
        self.open_eaclip_preset(menu, keys, cx);
        assert!(self.pending.is_none());
        assert!(self
            .error
            .as_deref()
            .is_some_and(|why| why.contains("变化")));
        self.triggers.replace_bindings(vec![original.clone()]);
        self.open_eaclip_preset(Verb::ClipToggle, keys, cx);
        assert!(self.pending.is_none());
        self.record_eaclip_shortcut(menu, cx);
        assert!(self
            .error
            .as_deref()
            .is_some_and(|reason| reason.contains("监听")));
        assert!(!self.recording && self.pending.is_none());
        self.test_data = true;
        assert!(self.record_block_for_listener(menu, ready, cx).is_some());
        self.test_data = false;
        for listener in [
            Listener::Offline,
            Listener::Paused,
            Listener::Rebuilding,
            Listener::Starting,
        ] {
            assert!(self.record_block_for_listener(menu, listener, cx).is_some());
        }
        self.message
            .update(cx, |input, cx| input.set_text("编辑中", cx));
        self.open_eaclip_preset(menu, keys, cx);
        assert!(self.pending.is_none());
        assert_eq!(self.message.read(cx).text_ref(), "编辑中");
        self.open_recorded_eaclip_draft(menu, mouse.clone(), ready, cx);
        assert!(self.pending.is_none());
        assert_eq!(self.message.read(cx).text_ref(), "编辑中");
        self.load_selected_message(cx);
        self.eaclip_changing = true;
        self.open_recorded_eaclip_draft(menu, mouse.clone(), ready, cx);
        assert!(self.pending.is_none());
        self.eaclip_changing = false;
        for cancel in [true, false] {
            self.recording = true;
            self.recording_intent = RecordingIntent::EaClip(menu);
            self.recording_held = mouse.held.clone();
            assert!(self.record_block_for_listener(menu, ready, cx).is_some());
            if cancel {
                self.cancel_recording(cx);
            } else {
                self.reset_recording();
            }
            assert!(self.recording_intent == RecordingIntent::New);
            assert!(self.recording_held.is_empty() && self.pending.is_none());
            assert!(self.take_recording(&mut mouse).is_none());
            assert_eq!(self.message.read(cx).text(), original.message);
        }
        // 录制与已有触发器相同的键，必须提示冲突，不能把选中的绑定改成 EaClip。
        self.open_recorded_eaclip_draft(menu, original.spec.clone(), ready, cx);
        assert!(self.conflict.is_some(), "{:?}", self.error);
        self.save(cx);
        assert!(self.conflict.is_some());
        self.discard_pending(cx);
        assert!(self.eaclip_recorded_draft.is_none());
        let mut count = 0;
        for verb in HISTORY_VERBS.into_iter().chain(WHEEL_VERBS) {
            let mut spec = mouse.clone();
            spec.id = original.spec.id;
            spec.process_scope.allow = vec!["chrome.exe".into()];
            spec.pointer_scope.allow = vec!["explorer.exe".into()];
            self.recording = true;
            self.recording_intent = RecordingIntent::EaClip(verb);
            self.recording_conditions = PRESETS[0].spec(0).conditions;
            assert!(self.take_recording(&mut spec) == Some(RecordingIntent::EaClip(verb)));
            self.open_recorded_eaclip_draft(verb, spec, ready, cx);
            let draft = self
                .pending
                .as_ref()
                .unwrap_or_else(|| panic!("{verb:?} {:?}", self.error));
            assert_ne!(draft.id, original.spec.id);
            assert_eq!(self.eaclip_recorded_draft, Some((draft.id, verb)));
            assert_eq!(draft.activation, mouse.activation);
            assert_eq!(draft.held, mouse.held);
            assert!(
                draft.conditions.is_empty()
                    && draft.process_scope.is_global()
                    && draft.pointer_scope.is_global()
            );
            assert!(self.conflict.is_none() && self.edited_spec.is_none());
            assert_eq!(
                self.draft_action,
                ActionSpec::Plugin(PluginActionRef::eaclip(verb))
            );
            assert_eq!(self.message.read(cx).text_ref(), verb.wheel_label());
            assert!(self.record_block_for_listener(menu, ready, cx).is_some());
            self.discard_pending(cx);
            count += 1;
        }
        assert_eq!(count, 21);
        self.open_recorded_eaclip_draft(menu, mouse.clone(), ready, cx);
        let draft = self.pending.clone().unwrap();
        self.clear_pending_for_rebind(draft.id);
        self.pending = Some(draft.clone());
        assert_eq!(self.eaclip_recorded_draft, Some((draft.id, menu)));
        // 即使外部方案是在录制结束后才出现，也应拦住保存，保留两份草稿。
        let review = config.with_file_name("bindings.json.reflex-review");
        std::fs::File::create_new(&review).unwrap();
        self.save(cx);
        assert!(self
            .error
            .as_deref()
            .is_some_and(|reason| reason.contains("首页")));
        assert_eq!(self.pending.as_ref(), Some(&draft));
        self.load_action(ActionSpec::Notification, cx);
        assert!(self.eaclip_recorded_draft.is_none());
        assert_eq!(self.pending.as_ref(), Some(&draft));
        self.discard_pending(cx);
        self.open_recorded_eaclip_draft(menu, mouse, ready, cx);
        assert!(self.pending.is_none() && review.is_file());
        assert_eq!(self.triggers.bindings(), &[original]);
        assert!(!self.executor.is_plugin_running(ID));
    }
}
