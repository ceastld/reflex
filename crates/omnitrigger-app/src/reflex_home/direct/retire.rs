//! 只清空或替换勾选的原始格。撤销限当前会话，并且只能还原刚刚核对过的那份轮盘。
mod candidates;
mod notes;
#[cfg(test)]
mod tests;
mod ui;

use super::{routes::Route, settings::Binding, ActionSpec, Review, WheelDefinition, Workspace};
use crate::{eaclip::Verb, wheels::WheelSlot};
use gpui::{point, px, Context};
use notes::NoteTarget;
use omnitrigger_core::ExcludedApplications;
use std::rc::Rc;

const CHANGED: &str = "轮盘、呼出组合或黑名单已变化，请返回重新核对。";
const EDITING: &str = "该布局有正在编辑的格子，请先到「轨道轮盘」完成或取消编辑。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Settings,
    Page,
    Note,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    layout: usize,
    index: usize,
    kind: Kind,
}

pub(super) const EDIT_LABEL: &str = "编辑轮盘";

pub(super) fn edit_target(slot: &WheelSlot) -> bool {
    slot.label.trim() == EDIT_LABEL || matches!(slot.action, ActionSpec::EditWheel {})
}

pub(super) fn plugin_target(slot: &WheelSlot, verb: Verb) -> bool {
    slot.label.trim() == verb.wheel_label()
        || matches!(&slot.action, ActionSpec::Plugin(reference)
            if Verb::from_wheel_action(reference) == Some(verb))
}

/// 只给桌面精简页使用，不扩展命令行能清空的格子。和手动清理共用同名、编号、
/// 场景、方位和通用布局是否还承担 Chrome 网页收藏的判断。
pub(super) fn optional_removals(wheel: &WheelDefinition) -> Vec<(Option<&str>, &WheelSlot)> {
    candidates::scan(wheel)
        .into_iter()
        .filter_map(|cell| {
            if !matches!(cell.kind, Kind::Page | Kind::Note) {
                return None;
            }
            let (process, slots) = match cell.layout {
                0 => (None, &wheel.slots),
                n => {
                    let app = wheel.app_overrides.get(n - 1)?;
                    (Some(app.process.as_str()), &app.slots)
                }
            };
            (slots.iter().filter(|slot| slot.scene.is_none()).count() > 1)
                .then(|| (process, &slots[cell.index]))
        })
        .collect()
}

/// 与手动清理共用旧调用、用途和方位核对。清空候选单独查询，只开放桌面上这两种旧格。
pub(super) fn route_cells(wheel: &WheelDefinition) -> Vec<(usize, usize, Route)> {
    let mut entries = Vec::new();
    for cell in candidates::scan(wheel) {
        let at = |route| (cell.layout, cell.index, route);
        match cell.kind {
            Kind::Settings => entries.push(at(Route::EditWheel)),
            Kind::Note => entries.extend(
                NoteTarget::ALL
                    .into_iter()
                    .filter_map(NoteTarget::verb)
                    .map(|verb| at(Route::EaClip(verb))),
            ),
            Kind::Page | Kind::Hidden => {
                let Some(app) = cell.layout.checked_sub(1).map(|i| &wheel.app_overrides[i]) else {
                    continue;
                };
                if !app.process.eq_ignore_ascii_case("@desktop") {
                    continue;
                }
                if cell.kind == Kind::Page {
                    entries.push(at(Route::EaClip(Verb::SaveTypedLink)));
                }
                if app.slots.iter().filter(|s| s.scene.is_none()).count() > 1 {
                    entries.push(at(if cell.kind == Kind::Page {
                        Route::ClearDesktopPage
                    } else {
                        Route::ClearDisabledHide
                    }));
                }
            }
        }
    }
    entries
}

struct Source {
    wheel: WheelDefinition,
    bindings: Vec<Binding>,
    excluded: ExcludedApplications,
}

#[derive(Clone)]
pub(in crate::reflex_home) struct Choice {
    source: Rc<Source>,
    cells: Rc<[Cell]>,
    selected: Vec<bool>,
    note_target: NoteTarget,
    edit_settings: bool,
}

pub(in crate::reflex_home) struct Undo {
    source: Rc<Source>,
    saved: WheelDefinition,
    count: usize,
    replacements: usize,
    // 直连记录中 count 是实际改动总数，含 Chrome 尾部追加的格子。
    history_added: Option<usize>,
}

impl Choice {
    fn new(
        wheel: &WheelDefinition,
        bindings: Vec<Binding>,
        excluded: &ExcludedApplications,
    ) -> Option<Self> {
        let cells = candidates::scan(wheel);
        if cells.is_empty() {
            return None;
        }
        Some(Self {
            source: Rc::new(Source {
                wheel: wheel.clone(),
                bindings,
                excluded: excluded.clone(),
            }),
            selected: vec![false; cells.len()],
            cells: cells.into(),
            note_target: NoteTarget::New,
            edit_settings: false,
        })
    }

    fn count(&self) -> usize {
        self.selected.iter().filter(|on| **on).count()
    }

    fn chosen(&self) -> impl Iterator<Item = &Cell> {
        self.cells
            .iter()
            .zip(&self.selected)
            .filter_map(|(cell, on)| on.then_some(cell))
    }

    fn replaces(&self, kind: Kind) -> bool {
        match kind {
            Kind::Settings => self.edit_settings,
            Kind::Note => self.note_target != NoteTarget::Clear,
            Kind::Page | Kind::Hidden => false,
        }
    }

    fn replacement_count(&self) -> usize {
        self.chosen()
            .filter(|cell| self.replaces(cell.kind))
            .count()
    }

    fn note_count(&self) -> usize {
        self.chosen()
            .filter(|cell| cell.kind == Kind::Note && self.replaces(cell.kind))
            .count()
    }

    fn action_label(&self) -> String {
        let notes = self.note_count();
        let replaced = self.replacement_count();
        let cleared = self.count() - replaced;
        let mut parts = Vec::new();
        if cleared > 0 {
            parts.push(format!("清空 {cleared} 格"));
        }
        if notes > 0 {
            parts.push(format!("{notes} 格改用{}", self.note_target.label()));
        }
        if replaced > notes {
            parts.push(format!("{} 格改为编辑轮盘", replaced - notes));
        }
        if parts.is_empty() {
            "保存所选".into()
        } else {
            parts.join("，")
        }
    }

    fn preview(&self) -> Result<WheelDefinition, String> {
        if self.count() == 0 {
            return Err("请选择要调整的格子。".into());
        }
        let mut after = self.source.wheel.clone();
        // 按原始下标倒序处理，避免清空其他格子后替换了错误的位置。
        let mut chosen: Vec<_> = self.chosen().copied().collect();
        chosen.sort_unstable_by_key(|cell| (cell.layout, cell.index));
        for Cell {
            layout,
            index,
            kind,
        } in chosen.into_iter().rev()
        {
            let (name, slots) = if layout == 0 {
                ("通用", &mut after.slots)
            } else {
                let app = &mut after.app_overrides[layout - 1];
                (app.process.as_str(), &mut app.slots)
            };
            if self.replaces(kind) {
                let result = if kind == Kind::Settings {
                    candidates::replace_settings(slots, index)
                } else {
                    self.note_target.replace(slots, index)
                };
                result.map_err(|reason| format!("「{name}」{reason}"))?;
                continue;
            }
            if slots.iter().filter(|s| s.scene.is_none()).count() < 2 {
                return Err(format!("「{name}」至少要保留一个普通格，请减少选择。"));
            }
            slots.remove(index);
        }
        after.validate()?;
        Ok(after)
    }
}

impl Workspace {
    pub(crate) fn forget_wheel_undo(&mut self) {
        self.home.wheel_undo = None;
        self.home.route_continue = None;
        self.home.local_routes.clear();
    }

    pub(super) fn retirement_bindings(&self, wheel: &WheelDefinition) -> Vec<Binding> {
        self.triggers.bindings().iter()
            .filter(|b|matches!(&b.action,ActionSpec::ShowWheel(reference) if reference.wheel_id == wheel.id))
            .cloned().collect()
    }

    fn retirement_choice(&self, wheel: &WheelDefinition) -> Option<Choice> {
        if self.test_data || !self.uses_wheel(wheel) || self.home.draft.is_some() {
            return None;
        }
        Choice::new(
            wheel,
            self.retirement_bindings(wheel),
            self.excluded_applications.saved(),
        )
    }

    fn check_retirement(&self, source: &Source, expected: &WheelDefinition) -> Result<(), String> {
        if self.test_data
            || self.legacy_close_requested
            || self.wheels_error.is_some()
            || self.page != crate::Page::Home
            || self.home.draft.is_some()
            || self.home.invalid.is_some()
            || self.home.edit.is_some()
            || self.recording
            || self.home.job.is_some()
            || self.home.trial.is_some()
            || !self.wheels.wheels.contains(expected)
            || self.retirement_bindings(expected) != source.bindings
            || self.excluded_applications.saved() != &source.excluded
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn check_edited_layout(
        &self,
        before: &WheelDefinition,
        after: &WheelDefinition,
    ) -> Result<(), String> {
        if self.wheel_cell.is_some() && self.wheel_selected.as_deref() == Some(&before.id) {
            let scope = self.wheel_scope_for(before);
            let changed = match scope.as_ref().and_then(|s| s.process()) {
                Some(process) => {
                    before.override_for_process(Some(process))
                        != after.override_for_process(Some(process))
                }
                None => before.slots != after.slots,
            };
            if changed {
                return Err(EDITING.into());
            }
        }
        Ok(())
    }

    fn open_retirement(&mut self, choice: Rc<Choice>, cx: &mut Context<Self>) {
        if !self.home_idle() {
            return;
        }
        if let Err(error) = self.check_retirement(&choice.source, &choice.source.wheel) {
            self.home.notice = Some(error);
        } else {
            self.home.wheel_batch = Some(Review::Retire(choice));
            self.home.notice = None;
        }
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn reviewing_retirement(&self, choice: &Rc<Choice>) -> bool {
        matches!(&self.home.wheel_batch,Some(Review::Retire(live)) if Rc::ptr_eq(choice,live))
    }

    fn toggle_retirement(&mut self, choice: &Rc<Choice>, index: usize, cx: &mut Context<Self>) {
        if let Some(Review::Retire(live)) = &mut self.home.wheel_batch {
            if Rc::ptr_eq(live, choice) && index < live.cells.len() {
                Rc::make_mut(live).selected[index] = !choice.selected[index];
                self.home.notice = None;
                cx.notify();
            }
        }
    }

    fn set_note_target(&mut self, choice: &Rc<Choice>, target: NoteTarget, cx: &mut Context<Self>) {
        if let Some(Review::Retire(live)) = &mut self.home.wheel_batch {
            if Rc::ptr_eq(live, choice) && choice.note_target != target {
                Rc::make_mut(live).note_target = target;
                self.home.notice = None;
                cx.notify();
            }
        }
    }

    fn set_edit_settings(&mut self, choice: &Rc<Choice>, edit: bool, cx: &mut Context<Self>) {
        if let Some(Review::Retire(live)) = &mut self.home.wheel_batch {
            if Rc::ptr_eq(live, choice) && choice.edit_settings != edit {
                Rc::make_mut(live).edit_settings = edit;
                self.home.notice = None;
                cx.notify();
            }
        }
    }

    fn retirement_preview(&self, choice: &Choice) -> Result<WheelDefinition, String> {
        self.check_retirement(&choice.source, &choice.source.wheel)?;
        if let Some(verb) = choice
            .note_target
            .verb()
            .filter(|_| choice.note_count() > 0)
        {
            self.eaclip_verb(&crate::plugins::PluginActionRef::eaclip(verb))
                .map_err(|_| "请先准备好日常 EaClip，整组未保存。".to_owned())?;
        }
        let after = choice.preview()?;
        self.check_edited_layout(&choice.source.wheel, &after)?;
        Ok(after)
    }

    fn close_retirement(&mut self, choice: &Rc<Choice>, cx: &mut Context<Self>) {
        if self.reviewing_retirement(choice) {
            self.home.wheel_batch = None;
            self.home.scroll.set_offset(point(px(0.), px(0.)));
            self.home.notice = None;
            cx.notify();
        }
    }

    fn write_retirement(
        &mut self,
        before: &WheelDefinition,
        after: &WheelDefinition,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.check_edited_layout(before, after)?;
        let mut next = self.wheels.clone();
        next.wheels
            .iter_mut()
            .find(|wheel| **wheel == *before)
            .ok_or(CHANGED)?
            .clone_from(after);
        self.commit_direct_wheels(next, cx)
    }

    fn save_retirement(
        &mut self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.reviewing_retirement(choice) {
            return Err(CHANGED.into());
        }
        let source = &choice.source;
        let saved = self.retirement_preview(choice)?;
        self.write_retirement(&source.wheel, &saved, cx)?;
        self.home.wheel_undo = Some(Rc::new(Undo {
            source: source.clone(),
            saved,
            count: choice.count(),
            replacements: choice.replacement_count(),
            history_added: None,
        }));
        self.close_retirement(choice, cx);
        Ok(())
    }

    pub(super) fn commit_history_change(
        &mut self,
        before: &WheelDefinition,
        after: &WheelDefinition,
        (replaced, added, cleared): (usize, usize, usize),
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let count = replaced + added + cleared;
        if before.id != after.id || before == after || count == 0 {
            return Err(CHANGED.into());
        }
        // 快捷键提案可能仍待用户确认。这里只记录当前轮盘及它的呼出条件。
        let source = Rc::new(Source {
            wheel: before.clone(),
            bindings: self.retirement_bindings(before),
            excluded: self.excluded_applications.saved().clone(),
        });
        self.write_retirement(before, after, cx)?;
        self.home.wheel_undo = Some(Rc::new(Undo {
            source,
            saved: after.clone(),
            count,
            replacements: replaced,
            history_added: Some(added),
        }));
        Ok(())
    }

    pub(super) fn undo_retirement(
        &mut self,
        record: &Rc<Undo>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.home_idle()
            || !self
                .home
                .wheel_undo
                .as_ref()
                .is_some_and(|live| Rc::ptr_eq(live, record))
        {
            return Err(CHANGED.into());
        }
        self.check_retirement(&record.source, &record.saved)?;
        self.write_retirement(&record.saved, &record.source.wheel, cx)?;
        self.home.wheel_undo = None;
        Ok(())
    }
}
