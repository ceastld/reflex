//! 在原格核对旧程序、动作包和外部调用。确认后才替换明确选择的格子。
use super::{
    editor_slot_key,
    replacements::{matching_cells, Cell},
    scope_view, slot_at, store_view, WheelScope,
};
use crate::{
    eaclip::{Verb, HISTORY_VERBS},
    legacy_wheel::recognize,
    plugins::PluginActionRef,
    scenes::CompiledScenes,
    wheel_scenes::WheelSlotKey,
    wheels::{WheelDefinition, WheelSlot},
    ActionSpec, Context, Workspace,
};
use std::{collections::BTreeSet, rc::Rc};

mod entry;
#[cfg(test)]
mod tests;
mod ui;

#[derive(Clone)]
pub(crate) struct Change {
    wheel: Rc<WheelDefinition>,
    pub(crate) scope: Option<WheelScope>,
    pub(crate) source: WheelSlot,
    pub(crate) verb: Verb,
    test_data: bool,
    others: Rc<[Cell]>,
    picked: BTreeSet<usize>,
    page: usize,
}

const CHANGED: &str = "格子或布局已变化，请重新选择要更换的动作。";

fn legacy_replacement(source: &WheelSlot, verb: Verb) -> bool {
    recognize(source)
        .is_some_and(|old| old == verb || (old == Verb::ClipToggle && verb.is_clipboard()))
}

impl Change {
    fn new(
        wheel: &WheelDefinition,
        scope: Option<WheelScope>,
        source: WheelSlot,
        verb: Verb,
        test_data: bool,
    ) -> Self {
        let mut change = Self {
            wheel: Rc::new(wheel.clone()),
            scope,
            source,
            verb,
            test_data,
            others: Rc::default(),
            picked: BTreeSet::new(),
            page: 0,
        };
        // 沿用格没有属于当前场景的原始槽位，只能在本场景新增覆盖。
        if !change.inherited() {
            if let Some(primary) = editor_slot_key(wheel, change.scope.as_ref(), &change.source) {
                let legacy = legacy_replacement(&change.source, verb);
                change.others = matching_cells(wheel, &change.source.action)
                    .filter(|cell| {
                        !legacy
                            || cell
                                .get(wheel)
                                .is_some_and(|(_, slot)| slot.label == change.source.label)
                    })
                    .filter(|cell| cell.runtime_key(wheel).is_some_and(|key| key != primary))
                    .collect();
            }
        }
        change
    }

    pub(crate) fn count(&self) -> usize {
        1 + self.picked.len()
    }

    fn toggle(&mut self, index: usize) {
        if index < self.others.len() && !self.picked.remove(&index) {
            self.picked.insert(index);
        }
    }

    fn select_all(&mut self, checked: bool) {
        self.picked.clear();
        if checked {
            self.picked.extend(0..self.others.len());
        }
    }

    fn selected_keys(&self) -> impl Iterator<Item = WheelSlotKey> + '_ {
        editor_slot_key(&self.wheel, self.scope.as_ref(), &self.source)
            .filter(|_| !self.inherited())
            .into_iter()
            .chain(
                self.picked
                    .iter()
                    .filter_map(|&i| self.others.get(i)?.runtime_key(&self.wheel)),
            )
    }

    pub(crate) fn inherited(&self) -> bool {
        self.scope
            .as_ref()
            .and_then(WheelScope::scene)
            .is_some_and(|name| self.source.scene.as_deref() != Some(name))
    }

    pub(crate) fn action(&self) -> ActionSpec {
        ActionSpec::Plugin(PluginActionRef::eaclip(self.verb))
    }

    fn apply(
        &self,
        wheel: &mut WheelDefinition,
        scope: Option<&WheelScope>,
        cell: Option<(u8, u8)>,
        scenes: &CompiledScenes,
        test_data: bool,
    ) -> Result<(), String> {
        if wheel != self.wheel.as_ref()
            || scope != self.scope.as_ref()
            || test_data != self.test_data
        {
            return Err(CHANGED.into());
        }
        let (ring, sector) = cell.ok_or(CHANGED)?;
        let mut view = scope_view(wheel, scope, scenes);
        let index = slot_at(&view, ring, sector).ok_or(CHANGED)?;
        if view.slots[index] != self.source {
            return Err(CHANGED.into());
        }
        if self.inherited() {
            if !self.picked.is_empty() {
                return Err(CHANGED.into());
            }
            // 沿用格只能在当前场景中覆盖，不改通用格或其他场景的来源。
            view.slots[index].action = self.action();
            return store_view(wheel, scope, view, scenes);
        }
        // 按原序号原位更新，保留均分布局及交错存放的场景格顺序。
        let key = editor_slot_key(wheel, scope, &self.source).ok_or(CHANGED)?;
        for &index in &self.picked {
            let cell = self.others.get(index).ok_or(CHANGED)?;
            let (_, slot) = cell.get(wheel).ok_or(CHANGED)?;
            if slot.action != self.source.action || cell.runtime_key(wheel).as_ref() == Some(&key) {
                return Err(CHANGED.into());
            }
        }
        let slots = match scope.and_then(WheelScope::process) {
            Some(process) => {
                &mut wheel
                    .app_overrides
                    .iter_mut()
                    .find(|app| app.process == process)
                    .ok_or(CHANGED)?
                    .slots
            }
            None => &mut wheel.slots,
        };
        let slot = slots.get_mut(key.source_index).ok_or(CHANGED)?;
        if slot.action != self.source.action
            || slot.label != self.source.label
            || slot.scene != self.source.scene
        {
            return Err(CHANGED.into());
        }
        slot.action = self.action();
        for &index in &self.picked {
            // 上方已逐格核对，期间只写 action，不改变布局或下标。
            self.others[index]
                .get_mut(wheel)
                .expect("已核对的格子")
                .action = self.action();
        }
        Ok(())
    }
}

impl Workspace {
    pub(super) fn review_history_change(
        &mut self,
        action: &ActionSpec,
        (ring, sector): (u8, u8),
        cx: &mut Context<Self>,
    ) -> bool {
        if self.wheel_history_change.is_some() {
            return true;
        }
        let ActionSpec::Plugin(reference) = action else {
            return false;
        };
        let Some(verb) = Verb::from_reference(reference)
            .filter(|v| HISTORY_VERBS.contains(v) || matches!(v, Verb::ClipShow | Verb::FileMenu))
        else {
            return false;
        };
        let Some(index) = self.selected_wheel_index() else {
            return true;
        };
        let wheel = &self.wheels.wheels[index];
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_scope_for(wheel) != self.wheel_scope
        {
            return true;
        }
        let view = scope_view(wheel, self.wheel_scope.as_ref(), &self.wheel_scenes);
        let Some(index) = slot_at(&view, ring, sector) else {
            return self.wheel_replacing;
        };
        let source = &view.slots[index];
        if !self.wheel_replacing {
            return true;
        }
        let supported = match &source.action {
            ActionSpec::External(_) => !self.test_data && legacy_replacement(source, verb),
            ActionSpec::Invoke(_) | ActionSpec::Command(_) => verb != Verb::FileMenu,
            _ => false,
        };
        if !supported {
            return false;
        }
        self.wheel_history_change = Some(Rc::new(Change::new(
            wheel,
            self.wheel_scope.clone(),
            source.clone(),
            verb,
            self.test_data,
        )));
        self.smooth_scroll.cancel("wheel-editor-content");
        self.smooth_scroll.reset("wheel-history-confirm");
        self.error = None;
        cx.notify();
        true
    }

    pub(crate) fn confirm_history_change(&mut self, change: &Rc<Change>, cx: &mut Context<Self>) {
        if self.recording
            || !self.wheel_replacing
            || !self
                .wheel_history_change
                .as_ref()
                .is_some_and(|active| Rc::ptr_eq(active, change))
        {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let mut proposed = self.wheels.clone();
        let wheel = &mut proposed.wheels[index];
        let scope = self.wheel_scope_for(wheel);
        if let Some(reason) = self.wheel_editor_unavailable(&change.action()) {
            self.error = Some(reason);
        } else if change.selected_keys().any(|key| {
            self.wheel_runtime_ids
                .get(&key)
                .is_some_and(|&id| self.action_running(id))
        }) {
            self.error = Some("所选格子中有动作正在执行，请等动作结束后再确认。".into());
        } else if let Err(error) = change.apply(
            wheel,
            scope.as_ref(),
            self.wheel_cell,
            &self.wheel_scenes,
            self.test_data,
        ) {
            self.wheel_history_change = None;
            self.error = Some(error);
        } else if self.commit_wheels(proposed, cx) {
            self.wheel_replacing = false;
            self.load_wheel_cell(cx);
            self.smooth_scroll.reset("wheel-editor-content");
            let target = if change.count() > 1 {
                format!("{} 格", change.count())
            } else {
                format!("“{}”", change.source.label)
            };
            self.status = format!("{target}已改用 EaClip · {}。", change.verb.wheel_label());
        }
        cx.notify();
    }
}
