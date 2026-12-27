//! 只根据保存的动作类型列出格子。清单不试运行动作，不检查磁盘或插件连接。
mod kind;
#[cfg(test)]
mod tests;
mod ui;

use super::*;
use crate::wheel_workspace::wheel_slot_view_location;
use kind::{Kind, FILTERS};
use std::rc::Rc;

const PAGE_SIZE: usize = 12;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Cursor {
    kind: Kind,
    page: usize,
}

// 每个列表存原始下标。同一格可属于多个依赖类别，全部列表始终只收录一次。
pub(super) struct Inventory {
    source: Rc<WheelDefinition>,
    scope: ReplacementScope,
    groups: Vec<(Kind, Vec<Cell>)>,
    cursor: Cursor,
}

impl Inventory {
    fn new(wheel: &WheelDefinition, scope: ReplacementScope) -> Self {
        Self {
            source: Rc::new(wheel.clone()),
            groups: Self::group(wheel, &scope),
            scope,
            cursor: Cursor::default(),
        }
    }

    fn group(wheel: &WheelDefinition, scope: &ReplacementScope) -> Vec<(Kind, Vec<Cell>)> {
        let mut groups = FILTERS.map(|kind| (kind, Vec::new()));
        for (layout, (name, slots)) in layouts(wheel).enumerate() {
            for (slot, entry) in slots.iter().enumerate() {
                if !scope.includes(name, entry) {
                    continue;
                }
                for (kind, cells) in &mut groups {
                    if kind.matches(&entry.action) {
                        cells.push(Cell { layout, slot });
                    }
                }
            }
        }
        groups
            .into_iter()
            .filter(|(_, cells)| !cells.is_empty())
            .collect()
    }

    pub(super) fn set_scope(&mut self, scope: ReplacementScope) {
        self.groups = Self::group(&self.source, &scope);
        self.scope = scope;
        self.cursor = Cursor::default();
    }

    fn cells(&self, kind: Kind) -> &[Cell] {
        self.groups
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(&[], |(_, cells)| cells.as_slice())
    }

    fn pages(&self) -> usize {
        self.cells(self.cursor.kind).len().div_ceil(PAGE_SIZE)
    }

    fn visible(&self) -> &[Cell] {
        let cells = self.cells(self.cursor.kind);
        let start = self.cursor.page * PAGE_SIZE;
        &cells[start..(start + PAGE_SIZE).min(cells.len())]
    }

    fn navigate(&mut self, from: Cursor, to: Cursor) -> bool {
        if from != self.cursor
            || from == to
            || (from.kind != to.kind && to.page != 0)
            || to.page >= self.cells(to.kind).len().div_ceil(PAGE_SIZE)
        {
            return false;
        }
        self.cursor = to;
        true
    }

    fn locate(
        &self,
        wheel: &WheelDefinition,
        scope: &ReplacementScope,
        cell: Cell,
        scenes: &CompiledScenes,
    ) -> Option<(Option<WheelScope>, (u8, u8))> {
        if self.source.as_ref() != wheel || &self.scope != scope || !self.visible().contains(&cell)
        {
            return None;
        }
        let (layout, slot) = cell.get(wheel)?;
        let key = location::location_key(wheel, layout, cell.slot, slot)?;
        wheel_slot_view_location(wheel, &key, &slot.label, scenes)
    }
}

impl Workspace {
    pub(crate) fn inventory_open(&self) -> bool {
        self.wheel_replacements
            .as_ref()
            .is_some_and(|p| p.inventory.is_some())
    }

    pub(crate) fn open_inventory(&mut self, cx: &mut Context<Self>) {
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
            || self.wheel_replacements.is_some()
            || self.wheel_layout_copy.is_some()
        {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let wheel = &self.wheels.wheels[index];
        let scope = ReplacementScope::Current(self.wheel_scope_for(wheel));
        self.wheel_replacements = Some(ReplacementPanel {
            inventory: Some(Inventory::new(wheel, scope)),
            ..Default::default()
        });
        self.process_picker.close(cx);
        self.wheel_reset_pending = None;
        self.smooth_scroll.cancel("wheel-editor-content");
        self.reset_external_scroll();
        cx.notify();
    }

    pub(crate) fn switch_inventory_scope(
        &mut self,
        scope: Option<WheelScope>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.wheel_replacements else {
            return;
        };
        let Some(inventory) = &mut panel.inventory else {
            return;
        };
        if self.wheel_cell.is_some() || self.recording {
            return;
        }
        self.wheel_scope_open = false;
        if self.wheel_scope != scope || panel.all_layouts {
            self.wheel_scope.clone_from(&scope);
            self.wheel_hover = None;
            panel.all_layouts = false;
            inventory.set_scope(ReplacementScope::Current(scope));
            self.reset_external_scroll();
        }
        cx.notify();
    }

    fn locate_inventory_slot(
        &mut self,
        source: &Rc<WheelDefinition>,
        cursor: Cursor,
        cell: Cell,
        cx: &mut Context<Self>,
    ) {
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
            || self.wheel_moving
        {
            return;
        }
        let Some(panel) = &self.wheel_replacements else {
            return;
        };
        let Some(inventory) = panel
            .inventory
            .as_ref()
            .filter(|i| Rc::ptr_eq(&i.source, source) && i.cursor == cursor)
        else {
            return;
        };
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let current = panel.scope(self.wheel_scope.as_ref());
        if let Some((scope, position)) = inventory.locate(
            &self.wheels.wheels[index],
            &current,
            cell,
            &self.wheel_scenes,
        ) {
            // 仍在同一轮盘，避免重新选择轮盘时清空未提交的名称和进程输入。
            self.wheel_scope = scope;
            self.wheel_scope_open = false;
            self.wheel_hover = None;
            self.smooth_scroll.reset("wheel-editor-content");
            self.select_wheel_cell(position, cx);
        }
    }
}
