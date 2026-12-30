//! 快搜只传轮盘标识、可见摘要和受支持的动作，不传命令或触发器草稿。
use super::{catalog, history_trigger, Binding, Picker, Verb, WheelDefinition, Workspace, CHROME};
use crate::{plugins::PluginActionRef, ActionSpec, Page};
use gpui::Context;
use omnitrigger_core::ExcludedApplications;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChromeTarget {
    pub(crate) id: String,
    pub(crate) name: String,
    slots: Option<usize>,
    trigger: Option<String>,
    excluded: bool,
    layout_revision: u64,
}

impl ChromeTarget {
    pub(crate) fn from_workspace(wheel: &WheelDefinition, workspace: &Workspace) -> Self {
        let mut target = Self::new(
            wheel,
            workspace.triggers.bindings(),
            workspace.excluded_applications.saved(),
        );
        target.layout_revision = workspace.wheel_layout_revision;
        target
    }

    pub(crate) fn new(
        wheel: &WheelDefinition,
        bindings: &[Binding],
        excluded: &ExcludedApplications,
    ) -> Self {
        let trigger = history_trigger(bindings, excluded, &wheel.id)
            .map(|binding| omnitrigger_windows::format_trigger(&binding.spec));
        Self {
            id: wheel.id.clone(),
            layout_revision: 0,
            name: wheel.name.clone(),
            slots: wheel
                .override_for_process(Some(CHROME))
                .map(|app| app.slots.len()),
            trigger,
            excluded: omnitrigger_core::canonical_process_name(CHROME)
                .is_some_and(|name| excluded.names().contains(&name)),
        }
    }

    pub(crate) fn priority(&self) -> (bool, bool) {
        (self.trigger.is_none(), self.slots.is_none())
    }

    pub(super) fn trigger_label(&self) -> String {
        if self.excluded {
            "Chrome 已被全局排除".into()
        } else if let Some(keys) = &self.trigger {
            format!("已有组合 {keys}")
        } else {
            "尚无适用的呼出组合".into()
        }
    }

    pub(crate) fn labels(&self, requested: &[Verb], duplicate: bool) -> (String, String) {
        let name = if duplicate {
            format!("{}（{}）", self.name, self.id)
        } else {
            self.name.clone()
        };
        let operation = self
            .slots
            .map_or_else(|| "添加专属布局".to_owned(), |n| format!("已有 {n} 格"));
        let mut detail = format!("{operation} · {}", self.trigger_label());
        if !requested.is_empty() {
            detail.push_str(" · ");
            detail.push_str(
                &requested
                    .iter()
                    .map(|verb| verb.wheel_label())
                    .collect::<Vec<_>>()
                    .join("、"),
            );
        }
        (format!("Chrome 轮盘 · {name}"), detail)
    }
}

pub(crate) fn supports_eaclip(verb: Verb) -> bool {
    catalog::COMMON_ACTIONS
        .iter()
        .any(|&(allowed, _)| allowed == verb)
        || catalog::FAVORITE_ACTIONS.contains(&verb)
        || matches!(verb, Verb::SavePageLink | Verb::CollectSelection)
}

pub(crate) fn eaclip_request(term: &str) -> Option<Vec<Verb>> {
    let mut requested = Vec::new();
    for word in term
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、'))
        .filter(|s| !s.is_empty())
    {
        let verb = Verb::exact_query(word)?;
        if !supports_eaclip(verb) {
            return None;
        }
        if !requested.contains(&verb) {
            requested.push(verb);
        }
    }
    (term.trim().is_empty() || !requested.is_empty()).then_some(requested)
}

impl Picker {
    /// 指定动作时只勾选请求的项目。已有动作不占第二格，独立新轮盘仍可选择。
    pub(super) fn preselect_eaclip(
        &mut self,
        requested: &[Verb],
        ready: impl Fn(&super::Choice) -> Result<(), String>,
    ) -> Result<(), String> {
        if requested.is_empty() {
            return Ok(());
        }
        self.positions = Default::default();
        self.moving = None;
        self.selected.iter_mut().for_each(|picks| picks.fill(false));
        let mut indices = Vec::new();
        for &verb in requested {
            let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            let (index, choice) = self
                .choices()
                .iter()
                .enumerate()
                .find(|(_, c)| c.action == action)
                .ok_or("动作已变化，请重新选择。")?;
            let group = choice.group;
            ready(choice)?;
            // 只在首次进入时置顶，手动勾选不会改变列表顺序。
            self.first_group.get_or_insert(group);
            indices.push(index);
        }
        for i in indices {
            self.selected[0][i] = !self.present(&self.choices()[i]);
            self.selected[1][i] = true;
        }
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn open_chrome_wheel(
        &mut self,
        target: &ChromeTarget,
        requested: &[Verb],
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.recording
            || self.mode.history_only()
            || self.legacy_close_requested
            || self.wheels_error.is_some()
            || self.binding_reload_notice.is_some()
        {
            return Err("当前无法编辑轮盘，请在轮盘页检查配置。".into());
        }
        // 不能用 switch_wheel，它可能自动保存另一个格子的名称。
        if self.has_wheel_draft(cx)
            || self.home_changes_pending()
            || self.preset_edit_id.is_some()
            || self.package_picker_for_draft
        {
            return Err("已保留正在编辑的内容，请先完成或取消后再配置 Chrome 轮盘。".into());
        }
        let wheel = self
            .wheels
            .wheels
            .iter()
            .find(|w| w.id == target.id)
            .filter(|w| ChromeTarget::from_workspace(w, self) == *target)
            .ok_or("轮盘或呼出组合已变化，请重新打开快搜。")?;
        let existing = wheel.override_for_process(Some(CHROME)).is_some();
        self.open_page(Page::Wheels, cx);
        self.select_wheel(target.id.clone(), cx);
        if existing {
            self.choose_wheel_application(CHROME, cx);
        }
        self.begin_chrome_picker(cx);
        let Some(mut picker) = self.chrome_picker.take() else {
            return Err("当前无法挑选 Chrome 动作，请先检查轮盘。".into());
        };
        if !requested.is_empty() {
            let selection = Rc::make_mut(&mut picker)
                .preselect_eaclip(requested, |c| self.can_choose_chrome_action(c));
            self.error = match selection {
                Err(reason) => Some(reason),
                Ok(()) if picker.count() == 0 => {
                    Some("这些动作已经在 Chrome 布局中，无需重复添加。".into())
                }
                Ok(()) => None,
            };
        }
        self.chrome_picker = Some(picker);
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::{WheelActionRef, Wheels};

    #[test]
    fn fast_request_accepts_each_common_action_once_and_keeps_history_separate_from_search() {
        let requested = eaclip_request(
            "文件菜单 jtb 打开剪贴板 剪贴板菜单 jtbss 聚合搜索 窗口菜单 文本菜单 ssjtb",
        )
        .unwrap();
        assert_eq!(requested, catalog::COMMON_ACTIONS.map(|(verb, _)| verb));
        assert_eq!(eaclip_request(" "), Some(vec![]));
        assert_eq!(eaclip_request("剪贴板设置"), None);
        assert_eq!(eaclip_request("wjcd 复制选区收藏"), None);
    }

    #[test]
    fn every_direct_picker_label_round_trips_through_search() {
        let wheels = Wheels::default();
        let mut picker = Picker::new(&wheels.wheels[0], None, String::new(), false);
        let names = picker
            .choices()
            .iter()
            .filter_map(|choice| match &choice.action {
                ActionSpec::Plugin(reference) => {
                    Some(Verb::from_reference(reference).unwrap().wheel_label())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("、");
        let requested = eaclip_request(&names).unwrap();
        assert_eq!(requested.len(), 16);
        picker.preselect_eaclip(&requested, |_| Ok(())).unwrap();
        for separate in [false, true] {
            picker.separate = separate;
            let slots = picker.slots().unwrap();
            assert_eq!(slots.len(), requested.len());
            for (slot, &verb) in slots.iter().zip(&requested) {
                assert_eq!(
                    slot.action,
                    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
                );
            }
        }
    }

    #[test]
    fn quick_preselection_skips_existing_entries_without_copying_scenes_or_legacy_actions() {
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        wheel.app_overrides.clear();
        wheel
            .copy_layout_to_application(None, "Chrome.EXE")
            .unwrap();
        let existing = &mut wheel.app_overrides[0].slots;
        existing[0].label = "自定义历史".into();
        existing[0].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
        existing[1].label = "文件菜单".into();
        existing[1].action = ActionSpec::Notification;
        existing[2].scene = Some("work".into());
        existing[2].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
        crate::wheel_workspace::position_slots(existing);
        let original = existing.clone();
        let mut picker = Picker::new(wheel, None, String::new(), false);
        let requested = eaclip_request("wjcd jtb").unwrap();
        picker.preselect_eaclip(&requested, |_| Ok(())).unwrap();
        assert_eq!(picker.count(), 1);
        let (added, id, process) = picker.proposal(&wheels, &[]).unwrap();
        assert_eq!(id, wheels.wheels[0].id);
        assert_eq!(process, "Chrome.EXE");
        let slots = &added.wheels[0].app_overrides[0].slots;
        assert_eq!(slots.len(), original.len() + 1);
        assert!(slots.starts_with(&original));
        assert_eq!(
            slots.last().unwrap().action,
            ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu))
        );
        assert_eq!(wheels.wheels[0].app_overrides[0].slots, original);
        picker.separate = true;
        assert_eq!(picker.count(), 2);
        assert_eq!(picker.slots().unwrap().len(), 2);
    }

    #[test]
    fn invalid_or_unavailable_pick_never_saves_partial_or_default_navigation() {
        let wheels = Wheels::default();
        let mut picker = Picker::new(&wheels.wheels[0], None, String::new(), false);
        assert_eq!(picker.count(), 4);
        let result = picker.preselect_eaclip(&[Verb::FileMenu, Verb::ClipToggle], |choice| {
            if choice.action == ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle)) {
                return Err("未启用".into());
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err(), "未启用");
        for separate in [false, true] {
            picker.separate = separate;
            assert_eq!(picker.count(), 0);
            assert!(picker.proposal(&wheels, &[]).is_err());
        }
    }

    #[test]
    fn chrome_target_marks_exclusions_and_ignores_unrelated_hotkeys() {
        let wheel = Wheels::default().wheels.remove(0);
        let mut binding = crate::settings::defaults().remove(0);
        binding.action = ActionSpec::ShowWheel(WheelActionRef {
            wheel_id: wheel.id.clone(),
        });
        binding.enabled = true;
        binding.spec.process_scope = Default::default();
        let blocked = ExcludedApplications::new(vec!["Chrome".into()]).unwrap();
        let target = ChromeTarget::new(&wheel, std::slice::from_ref(&binding), &blocked);
        assert!(target.trigger.is_none() && target.trigger_label().contains("全局排除"));
        binding.spec.process_scope.allow.push("code.exe".into());
        let other = ChromeTarget::new(&wheel, &[binding], &Default::default());
        assert!(other.trigger.is_none() && !other.excluded);
    }
}
