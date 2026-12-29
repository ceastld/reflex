//! 在「我的操作」中按原位替换轮盘入口。保存快捷键方案本身不会写轮盘。
use super::{detail_line, Preview};
use crate::{
    button, eaclip::Verb, plugins::PluginActionRef, settings, small, theme,
    wheels::WheelDefinition, ActionSpec, Tone, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div};

mod chrome;
mod common;
mod from_history;
mod history;
mod history_sources;
mod layout;
mod local;
mod retire;
mod route_review;
pub(crate) use route_review::WheelTrial;
pub(crate) mod routes;
mod routes_ui;
mod running;
#[cfg(test)]
mod tests;
pub(super) use local::Local;
pub(super) use retire::Undo;
use std::rc::Rc;

pub(super) enum Review {
    Local(Rc<Local>),
    Chrome(Rc<chrome::Choice>),
    Common(Rc<common::Batch>),
    History(Rc<history::Choice>),
    Retire(Rc<retire::Choice>),
}

#[derive(PartialEq, Eq)]
struct Cell {
    layout: usize,
    index: usize,
    scene: bool,
    verb: Verb,
}
#[derive(PartialEq, Eq)]
pub(super) struct Plan {
    source: WheelDefinition,
    original: Option<ActionSpec>,
    cells: Vec<Cell>,
    clips: usize,
    menus: usize,
}

fn direct(verb: Verb) -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
}

use crate::legacy_wheel::{legacy_id, product_clip, recognize};

impl Plan {
    // 跟随待确认的快捷键时，必须匹配这份旧调用，不能借用其他数据目录的入口。
    fn new(wheel: &WheelDefinition, old: &ActionSpec) -> Option<Self> {
        if !product_clip(old) {
            return None;
        }
        Self::scan(wheel, Some(old), false).filter(|plan| plan.clips > 0)
    }

    // 日常轮盘可以只剩一种动作。多份剪贴板输入只排除剪贴板，菜单仍单独核对。
    fn independent(wheel: &WheelDefinition) -> Option<Self> {
        let mut sources = history_sources::slots(wheel)
            .filter(|slot| slot.label == "剪贴板" && matches!(&slot.action,
                ActionSpec::Invoke(call) if call.package_id == "examples.n10-rust" && call.action_id == "toggle"))
            .map(|slot| &slot.action);
        let old = sources
            .next()
            .filter(|s| product_clip(s) && sources.all(|other| other == *s));
        Self::scan(wheel, old, true)
    }

    fn scan(wheel: &WheelDefinition, old: Option<&ActionSpec>, independent: bool) -> Option<Self> {
        let external = if independent {
            history_sources::clipboard(wheel)
        } else {
            None
        };
        let mut cells = Vec::new();
        let mut menu = None;
        let mut ambiguous = false;
        for (layout, slots) in std::iter::once(&wheel.slots)
            .chain(wheel.app_overrides.iter().map(|app| &app.slots))
            .enumerate()
        {
            let clip = if independent {
                history_sources::for_layout(slots, old, external)
            } else {
                old
            };
            for (index, slot) in slots.iter().enumerate() {
                let Some(verb) = recognize(slot) else {
                    continue;
                };
                if verb == Verb::ClipToggle && Some(&slot.action) != clip {
                    continue;
                }
                if verb == Verb::FileMenu {
                    ambiguous |= menu.is_some_and(|previous| previous != &slot.action);
                    menu = Some(&slot.action);
                }
                cells.push(Cell {
                    layout,
                    index,
                    scene: slot.scene.is_some(),
                    verb,
                });
            }
        }
        if ambiguous
            || menu.is_some_and(|source| history_sources::shares_clipboard_id(wheel, source))
        {
            cells.retain(|cell| cell.verb != Verb::FileMenu);
        }
        let clips = cells
            .iter()
            .filter(|cell| cell.verb == Verb::ClipToggle)
            .count();
        (!cells.is_empty()).then(|| Self {
            source: wheel.clone(),
            original: old.cloned(),
            clips,
            menus: cells.len() - clips,
            cells,
        })
    }

    fn verify(&self, wheel: &WheelDefinition, old: Option<&ActionSpec>) -> Result<(), String> {
        if wheel != &self.source || old != self.original.as_ref() {
            return Err("原轮盘或剪贴板动作已变化，请重新核对。".into());
        }
        Ok(())
    }

    fn apply(
        &self,
        wheel: &mut WheelDefinition,
        old: Option<&ActionSpec>,
        selected: impl Fn(&Cell) -> bool,
    ) -> Result<(), String> {
        self.verify(wheel, old)?;
        let mut chosen = self.cells.iter().filter(|cell| selected(cell)).peekable();
        if chosen.peek().is_none() {
            return Err("请选择要替换的布局。".into());
        }
        for cell in chosen {
            let slots = match cell.layout {
                0 => &mut wheel.slots,
                n => &mut wheel.app_overrides[n - 1].slots,
            };
            slots[cell.index].action = direct(cell.verb);
        }
        Ok(())
    }
}

impl Workspace {
    fn original_clip(&self, preview: &Preview) -> Option<&ActionSpec> {
        let [id] = preview.ids.as_slice() else {
            return None;
        };
        let before = self.binding(*id)?;
        let after = preview.after(*id)?;
        if self.test_data
            || preview.undo
            || !before.enabled
            || !after.enabled
            || after.action != direct(Verb::ClipToggle)
            || before.spec != after.spec
        {
            return None;
        }
        Some(&before.action)
    }

    fn remaining_history(&self, wheel: &WheelDefinition) -> Option<Plan> {
        if self.test_data || self.home.draft.is_some() || !self.uses_wheel(wheel) {
            return None;
        }
        Plan::independent(wheel)
    }

    fn commit_direct_wheels(
        &mut self,
        next: crate::Wheels,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.test_data
            || self.legacy_close_requested
            || self.recording
            || self.home.trial.is_some()
            || self.home.job.is_some()
            || self.wheels_error.is_some()
        {
            return Err("当前无法保存日常轮盘，请结束录制或试按后重试。".into());
        }
        if self.filtering_wheel() {
            return Err("请先处理轮盘页尚未保存的筛选。".into());
        }
        if !self.wheel_runtime_ids.is_empty() {
            running::check(&self.wheels, &next, |key| {
                self.wheel_runtime_ids
                    .get(key)
                    .is_some_and(|id| self.action_running(*id))
            })?;
        }
        next.save_layout_copy_checked(
            &settings::path(),
            &self.wheels,
            &self.wheel_scenes,
            self.triggers.bindings(),
            self.excluded_applications.saved(),
        )?;
        self.replace_wheels(next, cx);
        self.sync_bindings();
        Ok(())
    }

    pub(super) fn direct_wheel_review(
        &self,
        preview: &Preview,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let old = self.original_clip(preview)?;
        let mut row = div().flex().flex_col().gap(px(6.));
        let setup = self.inline_eaclip_setup(cx);
        let mut has_action = setup.is_some();
        row = row.children(setup);
        for (index, wheel) in self.wheels.wheels.iter().enumerate() {
            let Some(plan) = Plan::new(wheel, old) else {
                continue;
            };
            has_action = true;
            row = row.child(self.history_row(plan, index, Some(preview.ids[0]), cx));
        }
        has_action.then(|| {
            row.child(detail_line(
                "轮盘单独保存，撤销快捷键不影响轮盘。",
                theme::TEXT_SOFT,
            ))
        })
    }
}
