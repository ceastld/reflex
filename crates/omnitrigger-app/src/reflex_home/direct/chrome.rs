//! 一次确认当前 Chrome 的原位替换与空位追加，其他布局和场景格保持原样。
mod candidates;
#[cfg(test)]
mod tests;
mod ui;

use super::{
    direct, legacy_id, retire,
    routes::{ChromeRoute, Route},
    settings, ActionSpec, Review, Verb, WheelDefinition, Workspace,
};
use crate::{
    selection_actions::SearchSite,
    wheel_workspace::chrome_picker::{history_additions, history_trigger},
    wheels::WheelSlot,
};
use candidates::Candidate;
use gpui::{point, px, Context};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Browser,
    Page,
    Search,
    Copy,
    Settings,
    EditWheel,
}

impl Group {
    /// 确认页与最终格名共用目标名称，尤其要区分只读选区和发送 Ctrl+C。
    fn replacement_label(self) -> Option<&'static str> {
        match self {
            Self::Copy => Some(Verb::CollectCopy.wheel_label()),
            Self::Page => Some(Verb::SavePageLink.wheel_label()),
            Self::Settings => Some(Verb::FileMenu.wheel_label()),
            Self::EditWheel => Some(retire::EDIT_LABEL),
            Self::Browser | Self::Search => None,
        }
    }
}

/// 沿用 Chrome 页的旧调用和目标去重检查，命令行只接受四种固定的浏览器动作。
pub(super) fn browser_routes(wheel: &WheelDefinition) -> impl Iterator<Item = (usize, Route)> {
    candidates::scan_browser(wheel)
        .into_iter()
        .filter_map(|item| {
            if item.group != Group::Browser {
                return None;
            }
            [
                ChromeRoute::OpenBlank,
                ChromeRoute::CopyUrl,
                ChromeRoute::CopyMarkdown,
                ChromeRoute::CopyTitleUrl,
            ]
            .into_iter()
            .map(Route::Chrome)
            .find(|route| route.action().as_ref() == Some(&item.action))
            .map(|route| (item.index, route))
        })
}

#[derive(Clone)]
pub(in crate::reflex_home) struct Choice {
    source: Rc<WheelDefinition>,
    trigger: Rc<settings::Binding>,
    layout: usize,
    items: Rc<[Candidate]>,
    selected: Vec<bool>,
    site: SearchSite,
    add_history: bool,
}

struct Preview {
    wheel: WheelDefinition,
    replacements: usize,
    available: Vec<WheelSlot>,
    added: usize,
    remaining: usize,
}

impl Choice {
    fn new(
        wheel: &WheelDefinition,
        trigger: &settings::Binding,
        ready: impl Fn(&ActionSpec) -> bool,
    ) -> Option<Self> {
        let layout = wheel
            .app_overrides
            .iter()
            .position(|app| app.process.eq_ignore_ascii_case("chrome.exe"))?;
        let items = candidates::scan(wheel);
        let additions = history_additions(wheel);
        if items.is_empty() && additions.is_empty() {
            return None;
        }
        // 向搜索站点发送内容、模拟复制和改变格子用途都留给用户单独选择。
        let selected = items
            .iter()
            .map(|c| matches!(c.group, Group::Browser | Group::Page) && ready(&c.action))
            .collect();
        Some(Self {
            source: Rc::new(wheel.clone()),
            trigger: Rc::new(trigger.clone()),
            layout,
            items: items.into(),
            selected,
            site: SearchSite::GoogleHk,
            add_history: !additions.is_empty() && additions.iter().all(|s| ready(&s.action)),
        })
    }

    fn chosen(&self) -> impl Iterator<Item = &Candidate> {
        self.items
            .iter()
            .zip(&self.selected)
            .filter_map(|(item, on)| on.then_some(item))
    }

    fn preview(&self) -> Preview {
        let mut wheel = self.source.as_ref().clone();
        let slots = &mut wheel.app_overrides[self.layout].slots;
        let mut replacements = 0;
        for item in self.chosen() {
            let slot = &mut slots[item.index];
            if let Some(label) = item.group.replacement_label() {
                slot.label = label.into();
            }
            slot.action = match item.group {
                Group::Search => ActionSpec::Selection(self.site.action()),
                _ => item.action.clone(),
            };
            replacements += 1;
        }
        // 先核对已替换的格子再规划空位，设置菜单改作文件菜单后不再追加第二格。
        let available = history_additions(&wheel);
        let slots = &mut wheel.app_overrides[self.layout].slots;
        let remaining = slots
            .iter()
            .filter(|slot| legacy_id(&slot.action).is_some())
            .count();
        let added = if self.add_history {
            slots.extend_from_slice(&available);
            available.len()
        } else {
            0
        };
        Preview {
            wheel,
            replacements,
            available,
            added,
            remaining,
        }
    }

    fn check(
        &self,
        preview: &Preview,
        mut unavailable: impl FnMut(&ActionSpec) -> Option<String>,
    ) -> Result<(), String> {
        if preview.replacements + preview.added == 0 {
            return Err("请至少选择一项改动。".into());
        }
        let slots = &preview.wheel.app_overrides[self.layout].slots;
        if self.chosen().any(|item| item.group == Group::Search)
            && self.source.app_overrides[self.layout]
                .slots
                .iter()
                .any(|s| s.action == ActionSpec::Selection(self.site.action()))
        {
            return Err("Chrome 已有相同的搜索动作，请更换站点或保留原格。".into());
        }
        let changed = self.chosen().map(|item| &slots[item.index]);
        for slot in changed.chain(slots.iter().rev().take(preview.added)) {
            if let Some(reason) = unavailable(&slot.action) {
                return Err(format!("「{}」不可用，整组未保存。{reason}", slot.label));
            }
        }
        preview.wheel.validate()
    }
}

const CHANGED: &str = "Chrome 布局或呼出组合已改变，请返回重新核对。";

impl Workspace {
    fn chrome_choice(&self, wheel: &WheelDefinition) -> Option<Choice> {
        if self.test_data || self.home.draft.is_some() {
            return None;
        }
        let binding = history_trigger(
            self.triggers.bindings(),
            self.excluded_applications.saved(),
            &wheel.id,
        )?;
        Choice::new(wheel, binding, |action| self.action_available(action))
    }

    fn chrome_source_matches(&self, choice: &Choice) -> bool {
        !self.test_data
            && self.home.draft.is_none()
            && self.wheels.wheels.contains(&choice.source)
            && history_trigger(
                self.triggers.bindings(),
                self.excluded_applications.saved(),
                &choice.source.id,
            ) == Some(choice.trigger.as_ref())
    }

    fn open_chrome_review(&mut self, choice: Rc<Choice>, cx: &mut Context<Self>) {
        if !self.home_idle() || self.legacy_close_requested {
            return;
        }
        if !self.chrome_source_matches(&choice) {
            self.home.notice = Some(CHANGED.into());
        } else {
            self.home.wheel_batch = Some(Review::Chrome(choice));
            self.home.notice = None;
        }
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn showing_chrome(&self, choice: &Rc<Choice>) -> bool {
        matches!(&self.home.wheel_batch, Some(Review::Chrome(current)) if Rc::ptr_eq(current, choice))
    }

    fn edit_chrome_review(
        &mut self,
        expected: &Rc<Choice>,
        edit: impl FnOnce(&mut Choice),
        cx: &mut Context<Self>,
    ) {
        if let Some(Review::Chrome(current)) = &mut self.home.wheel_batch {
            if Rc::ptr_eq(current, expected) {
                let choice = Rc::make_mut(current);
                edit(choice);
                if choice.add_history && choice.preview().available.is_empty() {
                    choice.add_history = false;
                }
                self.home.notice = None;
                cx.notify();
            }
        }
    }

    fn close_chrome_review(&mut self, choice: &Rc<Choice>, cx: &mut Context<Self>) {
        if self.showing_chrome(choice) {
            self.home.wheel_batch = None;
            self.home.notice = None;
            self.home.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    fn save_chrome_review(
        &mut self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.showing_chrome(choice)
            || self.page != crate::Page::Home
            || !self.chrome_source_matches(choice)
        {
            return Err(CHANGED.into());
        }
        let preview = choice.preview();
        choice.check(&preview, |a| self.action_unavailable_reason(a))?;
        self.commit_history_change(
            &choice.source,
            &preview.wheel,
            (preview.replacements, preview.added, 0),
            cx,
        )?;
        self.close_chrome_review(choice, cx);
        Ok(())
    }
}
