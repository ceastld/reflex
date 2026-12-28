//! 在「我的操作」中按原位替换轮盘入口。保存快捷键方案本身不会写轮盘。
use super::{detail_line, Preview};
use crate::{
    button, eaclip::Verb, plugins::PluginActionRef, settings, small, theme,
    wheels::WheelDefinition, ActionSpec, Tone, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div};

mod chrome;
mod common;
mod history;
mod layout;
#[cfg(test)]
mod tests;
use std::rc::Rc;

pub(super) enum Review {
    Chrome(Rc<chrome::Choice>),
    Common(Rc<common::Batch>),
    History(Rc<history::Choice>),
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
    original: ActionSpec,
    cells: Vec<Cell>,
    clips: usize,
    menus: usize,
}

fn direct(verb: Verb) -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
}

fn legacy_id(action: &ActionSpec) -> Option<uuid::Uuid> {
    let ActionSpec::External(entry) = action else {
        return None;
    };
    let [arg] = entry.command.args.as_slice() else {
        return None;
    };
    let path = std::path::Path::new(&entry.command.program);
    if entry.disabled_reason.is_some()
        || entry.command.working_directory.is_some()
        || !entry.provider.eq_ignore_ascii_case("Quicker")
        || !path.is_absolute()
        || !path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new("QuickerStarter.exe")))
    {
        return None;
    }
    let id = arg.strip_prefix("quicker:runaction:")?;
    if id.len() != 36 {
        return None;
    }
    uuid::Uuid::parse_str(id).ok().filter(|v| !v.is_nil())
}

impl Plan {
    fn new(wheel: &WheelDefinition, old: &ActionSpec) -> Option<Self> {
        let ActionSpec::Invoke(call) = old else {
            return None;
        };
        if call.package_id != "examples.n10-rust"
            || call.action_id != "toggle"
            || call.action_version != 1
            || call.input.get("profile").is_some_and(|p| p != "product")
        {
            return None;
        }
        let mut cells = Vec::new();
        let mut menu = None;
        let mut ambiguous = false;
        for (layout, slots) in std::iter::once(&wheel.slots)
            .chain(wheel.app_overrides.iter().map(|app| &app.slots))
            .enumerate()
        {
            for (index, slot) in slots.iter().enumerate() {
                let verb = if slot.label == "剪贴板" && slot.action == *old {
                    Verb::ClipToggle
                } else if slot.label == "文件菜单" && legacy_id(&slot.action).is_some() {
                    ambiguous |= menu.is_some_and(|previous| previous != &slot.action);
                    menu = Some(&slot.action);
                    Verb::FileMenu
                } else {
                    continue;
                };
                cells.push(Cell {
                    layout,
                    index,
                    scene: slot.scene.is_some(),
                    verb,
                });
            }
        }
        if ambiguous {
            cells.retain(|cell| cell.verb != Verb::FileMenu);
        }
        let clips = cells
            .iter()
            .filter(|cell| cell.verb == Verb::ClipToggle)
            .count();
        (clips > 0).then(|| Self {
            source: wheel.clone(),
            original: old.clone(),
            clips,
            menus: cells.len() - clips,
            cells,
        })
    }

    fn verify(&self, wheel: &WheelDefinition, old: &ActionSpec) -> Result<(), String> {
        if wheel != &self.source || old != &self.original {
            return Err("原轮盘或剪贴板动作已变化，请重新核对。".into());
        }
        Ok(())
    }

    fn apply(
        &self,
        wheel: &mut WheelDefinition,
        old: &ActionSpec,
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

    // 先确认快捷键也不丢失轮盘入口。只在日常档已有启用的直连快捷键、
    // 同轮盘只剩一种旧剪贴板调用时提供。绝不根据同名格子推断要用哪套旧参数。
    fn remaining_history(&self, wheel: &WheelDefinition) -> Option<Plan> {
        let clip = direct(Verb::ClipToggle);
        if self.test_data
            || self.home.draft.is_some()
            || !self.uses_wheel(wheel)
            || !self
                .triggers
                .bindings()
                .iter()
                .any(|b| b.enabled && b.action == clip)
        {
            return None;
        }
        let mut sources = wheel.slots.iter()
            .chain(wheel.app_overrides.iter().flat_map(|app| &app.slots))
            .filter(|slot| slot.label == "剪贴板" && matches!(&slot.action,
                ActionSpec::Invoke(call) if call.package_id == "examples.n10-rust" && call.action_id == "toggle"))
            .map(|slot| &slot.action);
        let source = sources.next()?;
        if sources.any(|s| s != source) {
            return None;
        }
        Plan::new(wheel, source)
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
        for (wheel, updated) in self.wheels.wheels.iter().zip(&next.wheels) {
            if wheel == updated {
                continue;
            }
            let layouts = std::iter::once((None, &wheel.slots, &updated.slots)).chain(
                wheel
                    .app_overrides
                    .iter()
                    .zip(&updated.app_overrides)
                    .map(|(prev, new)| (Some(prev.process.as_str()), &prev.slots, &new.slots)),
            );
            for (app, before, after) in layouts {
                for (index, (old, new)) in before.iter().zip(after).enumerate() {
                    if old.action == new.action {
                        continue;
                    }
                    let key = crate::wheel_scenes::WheelSlotKey::new(wheel, app, index);
                    if self
                        .wheel_runtime_ids
                        .get(&key)
                        .is_some_and(|id| self.action_running(*id))
                    {
                        return Err(format!(
                            "「{}」仍在执行，整组未保存。请稍后重试。",
                            old.label
                        ));
                    }
                }
            }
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
