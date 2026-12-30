//! 从目录配置 Chrome，可显式沿用当前轮盘的通用格。独立新轮盘不复制源轮盘配置。
mod catalog;
mod entry;
pub(crate) use entry::{eaclip_request, supports_eaclip, ChromeTarget};
#[cfg(test)]
mod inherit_tests;
mod placement;
#[cfg(test)]
mod placement_tests;
mod plan;
#[cfg(test)]
mod tests;
mod ui;

use super::{chrome_links, filtered_identity, WheelScope};
use crate::{
    eaclip::Verb,
    plugins::PluginActionRef,
    selection_actions::SearchSite,
    settings::Binding,
    wheels::{WheelDefinition, WheelSlot, Wheels},
    ActionSpec, Context, Workspace,
};
use catalog::Choice;
use std::rc::Rc;

const CHROME: &str = "chrome.exe";
const SCROLL: &str = "chrome-action-picker";
const CHANGED: &str = "来源轮盘或编辑范围已变化，请取消后重新挑选。";

/// 首页补位沿用已有的启用组合，另有指针或位置条件时仍由触发器判断。
pub(crate) fn history_trigger<'a>(
    bindings: &'a [Binding],
    excluded: &omnitrigger_core::ExcludedApplications,
    wheel_id: &str,
) -> Option<&'a Binding> {
    let name = omnitrigger_core::canonical_process_name(CHROME)?;
    if excluded.names().contains(&name) {
        return None;
    }
    super::application_binding(bindings, wheel_id, CHROME).filter(|binding| binding.enabled)
}

/// 首页只补已有 Chrome 布局中明确缺少的入口。遇到同名、旧调用或场景已有时
/// 留给轮盘编辑器逐格处理，不在确认替换的同时为它另添一个普通格。
pub(crate) fn history_additions(wheel: &WheelDefinition) -> Vec<WheelSlot> {
    let Some(app) = wheel.override_for_process(Some(CHROME)) else {
        return Vec::new();
    };
    let choices = catalog::history_choices();
    let missing = choices.each_ref().map(|choice| {
        let clip = choice.action == ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
        !app.slots.iter().any(|slot| {
            let label = slot.label.trim();
            label == choice.label
                || (clip && matches!(label, "剪贴板历史" | "切换剪贴板历史"))
                || (clip
                    && matches!(&slot.action, ActionSpec::Invoke(call)
                    if call.package_id == "examples.n10-rust" && call.action_id == "toggle"))
                || matches!((&slot.action, &choice.action),
                    (ActionSpec::Plugin(old), ActionSpec::Plugin(new))
                        if old.plugin_id == new.plugin_id && old.action_id == new.action_id)
        })
    });
    if !missing.contains(&true) {
        return Vec::new();
    }
    match plan::arrange(&app.slots, &choices, &missing) {
        // 不把原有的均分布局转换成显式方位，首页只允许纯追加。
        Ok(mut slots) if slots.starts_with(&app.slots) => slots.split_off(app.slots.len()),
        _ => Vec::new(),
    }
}

#[derive(Clone)]
pub(crate) struct Picker {
    source: Rc<WheelDefinition>,
    scope: Option<WheelScope>,
    input: String,
    test_data: bool,
    separate: bool,
    inherit_common: bool,
    first_group: Option<&'static str>,
    // 两个目标分别保留勾选、搜索站点和网页收藏类型。
    choices: [Rc<[Choice]>; 2],
    selected: [Vec<bool>; 2],
    // 三种预览各自保存新增动作的目录编号与位置，选中的源格只属于当前一次移动。
    positions: [Vec<(usize, crate::wheels::WheelPosition)>; 3],
    moving: Option<(u8, u8)>,
}

impl Picker {
    fn new(
        wheel: &WheelDefinition,
        scope: Option<WheelScope>,
        input: String,
        test_data: bool,
    ) -> Self {
        let choices: Rc<[Choice]> = catalog::choices().into();
        let defaults: Vec<bool> = choices.iter().map(|choice| choice.ring == 0).collect();
        let current = if wheel.override_for_process(Some(CHROME)).is_some() {
            vec![false; choices.len()]
        } else {
            defaults.clone()
        };
        Self {
            source: Rc::new(wheel.clone()),
            scope,
            input,
            test_data,
            choices: [choices.clone(), choices],
            separate: false,
            inherit_common: false,
            first_group: None,
            selected: [current, defaults],
            positions: Default::default(),
            moving: None,
        }
    }

    fn has_layout(&self) -> bool {
        self.source.override_for_process(Some(CHROME)).is_some()
    }

    fn inheriting(&self) -> bool {
        self.inherit_common && !self.separate && !self.has_layout()
    }

    fn set_inherit(&mut self, include: bool) {
        self.moving = None;
        if !self.separate && !self.has_layout() {
            self.inherit_common = include;
        }
    }

    fn original(&self) -> &[WheelSlot] {
        if self.separate {
            return &[];
        }
        if self.inheriting() {
            return &self.source.slots;
        }
        self.source
            .override_for_process(Some(CHROME))
            .map_or(&[], |app| &app.slots)
    }

    fn choices(&self) -> &[Choice] {
        &self.choices[usize::from(self.separate)]
    }

    fn picks(&self) -> &[bool] {
        &self.selected[usize::from(self.separate)]
    }

    // 沿用通用格时仅遮住已有动作，不改动原勾选。切回「仅用所选」时保持用户的选择。
    fn additions(&self) -> impl Iterator<Item = &Choice> {
        self.choices()
            .iter()
            .zip(self.picks())
            .filter_map(|(choice, &picked)| (picked && !self.present(choice)).then_some(choice))
    }

    fn count(&self) -> usize {
        self.additions().count()
    }

    fn present(&self, choice: &Choice) -> bool {
        self.original()
            .iter()
            .any(|slot| slot.scene.is_none() && slot.action == choice.action)
    }

    // 名称相似只能提示用户核对，不能证明原动作等价。
    fn reminder(&self, choice: &Choice) -> Option<&'static str> {
        if self.present(choice) {
            return Some("已有");
        }
        if self
            .original()
            .iter()
            .any(|slot| slot.scene.is_some() && slot.action == choice.action)
        {
            return Some("场景已有");
        }
        if self
            .original()
            .iter()
            .any(|slot| slot.label.trim().eq_ignore_ascii_case(choice.label))
        {
            return Some("同名");
        }
        let alias = self.original().iter().any(|slot| {
            chrome_links::LINKS
                .iter()
                .chain([&chrome_links::BLANK, &chrome_links::INCOGNITO])
                .any(|page| page.label == choice.label && page.matches(&slot.label))
        });
        alias.then_some("近似")
    }

    fn toggle(&mut self, index: usize) {
        if self.choices().get(index).is_some_and(|c| !self.present(c)) {
            self.moving = None;
            let pick = &mut self.selected[usize::from(self.separate)][index];
            *pick = !*pick;
        }
    }

    fn set_search_site(&mut self, site: SearchSite) {
        self.change_choice(
            |c| c.search_site().is_some(),
            |c| {
                c.action = ActionSpec::Selection(site.action());
            },
        );
    }

    fn set_page_collection(&mut self, verb: Verb) {
        let hint = match verb {
            Verb::SavePageLink => chrome_links::SAVE_LINK_HINT,
            Verb::CollectPage => chrome_links::PAGE_TEXT_HINT,
            _ => return,
        };
        self.change_choice(
            |c| c.page_collection().is_some(),
            |c| {
                c.action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
                c.label = verb.wheel_label();
                c.hint = hint;
            },
        );
    }

    fn change_choice(&mut self, find: impl Fn(&Choice) -> bool, update: impl FnOnce(&mut Choice)) {
        self.moving = None;
        let Some(index) = self.choices().iter().position(find) else {
            return;
        };
        let target = usize::from(self.separate);
        update(&mut Rc::make_mut(&mut self.choices[target])[index]);
        if !self.inheriting() && self.present(&self.choices()[index]) {
            self.selected[target][index] = false;
        }
    }

    fn proposal(
        &self,
        wheels: &Wheels,
        bindings: &[Binding],
    ) -> Result<(Wheels, String, String), String> {
        let mut proposed = wheels.clone();
        let source = proposed
            .wheels
            .iter_mut()
            .find(|w| w.id == self.source.id)
            .ok_or(CHANGED)?;
        if source != self.source.as_ref() {
            return Err(CHANGED.into());
        }
        if self.moving.is_some() {
            return Err("请选择目标位置，或再点一次原格取消移动。".into());
        }
        if self.count() == 0 {
            return Err("请至少选择一个动作。".into());
        }
        let slots = self.slots()?;
        let destination = if self.separate {
            let (id, name) = filtered_identity(wheels, bindings, "Chrome")?;
            let mut fresh = Wheels::default().wheels.remove(0);
            fresh.id = id;
            fresh.name = name;
            proposed.wheels.push(fresh);
            proposed.wheels.last_mut().expect("刚新增的轮盘")
        } else {
            source
        };
        if destination.override_for_process(Some(CHROME)).is_none() {
            destination.copy_layout_to_application(None, CHROME)?;
        }
        let layout = destination
            .app_overrides
            .iter_mut()
            .find(|app| app.process.eq_ignore_ascii_case(CHROME))
            .ok_or(CHANGED)?;
        layout.slots = slots;
        let process = layout.process.clone();
        let id = destination.id.clone();
        destination.validate()?;
        Ok((proposed, id, process))
    }
}

impl Workspace {
    fn chrome_picker_source(&self, cx: &Context<Self>) -> Option<(&WheelDefinition, String)> {
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
            || self.wheel_preview.is_some()
            || self.wheel_layout_copy.is_some()
            || self.wheel_replacements.is_some()
            || self.wheel_reset_pending.is_some()
        {
            return None;
        }
        let wheel = self.wheels.wheels.get(self.selected_wheel_index()?)?;
        if self.wheel_scope_for(wheel) != self.wheel_scope {
            return None;
        }
        let input = self.wheel_copy_target.read(cx).text_ref().trim().to_owned();
        let chrome = if input.is_empty() {
            self.wheel_scope.is_none()
                || matches!(&self.wheel_scope, Some(WheelScope::App(process)) if process.eq_ignore_ascii_case(CHROME))
        } else {
            crate::wheels::application_target(&input)
                .is_ok_and(|target| target.eq_ignore_ascii_case(CHROME))
        };
        chrome.then_some((wheel, input))
    }

    pub(crate) fn can_begin_chrome_picker(&self, cx: &Context<Self>) -> bool {
        self.chrome_picker.is_none() && self.chrome_picker_source(cx).is_some()
    }

    pub(crate) fn begin_chrome_picker(&mut self, cx: &mut Context<Self>) {
        if self.chrome_picker.is_some() {
            return;
        }
        let Some((source, input)) = self.chrome_picker_source(cx) else {
            return;
        };
        self.chrome_picker = Some(Rc::new(Picker::new(
            source,
            self.wheel_scope.clone(),
            input,
            self.test_data,
        )));
        self.wheel_hover = None;
        self.wheel_scope_open = false;
        self.process_picker.close(cx);
        self.smooth_scroll.cancel("wheel-editor-content");
        self.smooth_scroll.reset(SCROLL);
        self.error = None;
        cx.notify();
    }

    fn picker_shown(&self, shown: &Rc<Picker>) -> bool {
        self.chrome_picker
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, shown))
    }

    fn can_choose_chrome_action(&self, choice: &Choice) -> Result<(), String> {
        // 浏览器动作可先配置后连接。这里的插件操作明确指向日常 EaClip，
        // 不能把测试档内置的文字历史当成日常剪贴板。
        if matches!(choice.action, ActionSpec::Plugin(_)) {
            if self.test_data {
                return Err("测试档不连接日常 EaClip。".into());
            }
            if let Some(reason) = self.action_unavailable_reason(&choice.action) {
                return Err(reason);
            }
        }
        Ok(())
    }

    fn save_chrome_picker(&mut self, shown: &Rc<Picker>, cx: &mut Context<Self>) {
        if !self.picker_shown(shown) {
            return;
        }
        let proposal = (|| {
            let (source, input) = self.chrome_picker_source(cx).ok_or(CHANGED)?;
            if source != shown.source.as_ref()
                || self.wheel_scope != shown.scope
                || self.test_data != shown.test_data
                || input != shown.input
            {
                return Err(CHANGED.to_string());
            }
            for choice in shown.additions() {
                self.can_choose_chrome_action(choice)?;
            }
            shown.proposal(&self.wheels, self.triggers.bindings())
        })();
        let (proposed, id, process) = match proposal {
            Ok(proposal) => proposal,
            Err(reason) => {
                self.error = Some(reason);
                cx.notify();
                return;
            }
        };
        let name_dirty = self.wheel_name.read(cx).text_ref() != shown.source.name;
        if !self.commit_replacements(proposed, shown.separate, cx) {
            return;
        }
        if shown.separate {
            self.status = format!(
                "已新建 Chrome 精简轮盘，含 {} 个 Chrome 动作。尚未设置呼出组合。",
                shown.count()
            );
            if name_dirty {
                return;
            }
            self.select_wheel(id, cx);
        } else if shown.inheriting() {
            self.status = format!(
                "已为 Chrome 沿用通用布局并新增 {} 格。以后可单独编辑。",
                shown.count()
            );
        } else {
            self.status = format!("已在 Chrome 布局添加 {} 个动作。", shown.count());
        }
        self.set_wheel_scope(Some(WheelScope::App(process)), cx);
        self.smooth_scroll.reset("wheel-editor-content");
    }
}
