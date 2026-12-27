//! 将当前应用的完整布局复制到同档的另一个轮盘。只改目标的槽位，绑定仍引用原 ID。
mod diff;
#[cfg(test)]
mod tests;
mod ui;

use super::{application_binding, SaveCheck, WheelScope, WheelSlotKey, Workspace, RING_NAMES};
use crate::{
    scenes::CompiledScenes,
    settings::Binding,
    wheel_scenes::effective_scene_scope,
    wheels::{WheelApplicationOverride, WheelDefinition, WheelSlot, Wheels},
    ActionSpec, Context,
};
use omnitrigger_core::ProcessScope;
use std::collections::BTreeMap;

const PAGE_SIZE: usize = 10;
pub(crate) const SCROLL_ID: &str = "wheel-layout-copy";
const STALE: &str = "布局、呼出绑定或场景已变化，请重新载入后再核对。";

struct Layout {
    id: String,
    name: String,
    app: WheelApplicationOverride,
}

impl Layout {
    fn capture(wheel: &WheelDefinition, app: &WheelApplicationOverride) -> Self {
        Self {
            id: wheel.id.clone(),
            name: wheel.name.clone(),
            app: app.clone(),
        }
    }

    fn matches(&self, wheel: &WheelDefinition) -> bool {
        self.id == wheel.id
            && self.name == wheel.name
            && wheel.override_for_process(Some(&self.app.process)) == Some(&self.app)
    }
}

fn targets<'a>(
    wheels: &'a Wheels,
    source_id: &'a str,
    app: &'a WheelApplicationOverride,
) -> impl Iterator<Item = (&'a WheelDefinition, &'a WheelApplicationOverride)> {
    wheels
        .wheels
        .iter()
        .filter(move |wheel| wheel.id != source_id)
        .filter_map(move |wheel| {
            let target = wheel.override_for_process(Some(&app.process))?;
            (target.slots != app.slots).then_some((wheel, target))
        })
}

type UsedScenes = BTreeMap<String, ProcessScope>;

fn used_scenes(
    source: &Layout,
    target: &Layout,
    scenes: &CompiledScenes,
) -> Result<UsedScenes, String> {
    let mut used = BTreeMap::new();
    for name in source
        .app
        .slots
        .iter()
        .chain(&target.app.slots)
        .filter_map(|s| s.scene.as_ref())
    {
        if let std::collections::btree_map::Entry::Vacant(entry) = used.entry(name.clone()) {
            entry.insert(effective_scene_scope(scenes, name)?);
        }
    }
    Ok(used)
}

struct Review {
    target: Layout,
    changes: Vec<diff::Change>,
    bindings: Vec<Binding>,
    scenes: UsedScenes,
    page: usize,
}

impl Review {
    fn pages(&self) -> usize {
        self.changes.len().div_ceil(PAGE_SIZE)
    }

    fn last_page(&self) -> bool {
        self.page + 1 == self.pages()
    }
}

pub(crate) struct LayoutCopy {
    source: Layout,
    review: Option<Review>,
}

impl LayoutCopy {
    fn choose(
        &mut self,
        wheels: &Wheels,
        id: &str,
        bindings: &[Binding],
        scenes: &CompiledScenes,
    ) -> Result<(), String> {
        let (wheel, app) = targets(wheels, &self.source.id, &self.source.app)
            .find(|(wheel, _)| wheel.id == id)
            .ok_or(STALE)?;
        let target = Layout::capture(wheel, app);
        let changes = diff::changes(&app.slots, &self.source.app.slots);
        if changes.is_empty() {
            return Err("两个应用布局已相同，无需覆盖。".into());
        }
        self.review = Some(Review {
            scenes: used_scenes(&self.source, &target, scenes)?,
            target,
            changes,
            bindings: bindings.to_vec(),
            page: 0,
        });
        Ok(())
    }

    fn build(
        &self,
        wheels: &Wheels,
        selected: &str,
        process: &str,
        bindings: &[Binding],
        scenes: &CompiledScenes,
    ) -> Result<Wheels, String> {
        let review = self
            .review
            .as_ref()
            .filter(|r| r.last_page())
            .ok_or("请先核对到末页。")?;
        let target = &review.target;
        if self.source.id != selected
            || self.source.app.process != process
            || !wheels.wheels.iter().any(|wheel| self.source.matches(wheel))
            || review.bindings != bindings
            || review.scenes != used_scenes(&self.source, target, scenes)?
        {
            return Err(STALE.into());
        }
        let index = wheels
            .wheels
            .iter()
            .position(|wheel| {
                target.matches(wheel)
                    && wheel.id != selected
                    && wheel.override_for_process(Some(process)) == Some(&target.app)
            })
            .ok_or(STALE)?;
        let mut proposed = wheels.clone();
        let destination = &mut proposed.wheels[index];
        // 编辑视图会隐藏场景格和转换均分方位，不能用于完整布局复制。
        let app = destination
            .app_overrides
            .iter_mut()
            .find(|app| app.process == target.app.process)
            .ok_or(STALE)?;
        app.slots.clone_from(&self.source.app.slots);
        destination.validate()?;
        crate::wheel_scenes::check_wheel(destination, scenes)?;
        Ok(proposed)
    }
}

impl Workspace {
    fn layout_source(&self) -> Option<(&WheelDefinition, &WheelApplicationOverride)> {
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
            || self.wheel_replacements.is_some()
            || self.wheel_reset_pending.is_some()
        {
            return None;
        }
        let wheel = self.wheels.wheels.get(self.selected_wheel_index()?)?;
        let WheelScope::App(process) = self.wheel_scope.as_ref()? else {
            return None;
        };
        Some((wheel, wheel.override_for_process(Some(process))?))
    }

    pub(crate) fn has_layout_targets(&self) -> bool {
        self.layout_source()
            .is_some_and(|(wheel, app)| targets(&self.wheels, &wheel.id, app).next().is_some())
    }

    pub(crate) fn begin_layout_copy(&mut self, cx: &mut Context<Self>) {
        let Some((wheel, app)) = self.layout_source() else {
            return;
        };
        let source = Layout::capture(wheel, app);
        let single = {
            let mut options = targets(&self.wheels, &wheel.id, app);
            let Some((first, _)) = options.next() else {
                return;
            };
            options.next().is_none().then(|| first.id.clone())
        };
        self.process_picker.close(cx);
        self.smooth_scroll.cancel("wheel-editor-content");
        self.smooth_scroll.reset(SCROLL_ID);
        self.error = None;
        self.wheel_layout_copy = Some(LayoutCopy {
            source,
            review: None,
        });
        if let Some(id) = single {
            self.choose_layout_target(&id, cx);
        }
        cx.notify();
    }

    fn choose_layout_target(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(copy) = self
            .wheel_layout_copy
            .as_mut()
            .filter(|copy| copy.review.is_none())
        {
            self.error = copy
                .choose(
                    &self.wheels,
                    id,
                    self.triggers.bindings(),
                    &self.wheel_scenes,
                )
                .err();
            self.smooth_scroll.reset(SCROLL_ID);
            cx.notify();
        }
    }

    fn confirm_layout_copy(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = &self.wheel_layout_copy else {
            return;
        };
        let Some(review) = &copy.review else {
            return;
        };
        let Some((source, app)) = self.layout_source() else {
            return;
        };
        let proposed = match copy.build(
            &self.wheels,
            &source.id,
            &app.process,
            self.triggers.bindings(),
            &self.wheel_scenes,
        ) {
            Ok(proposed) => proposed,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let target = &review.target;
        let wheel = self
            .wheels
            .wheels
            .iter()
            .find(|w| w.id == target.id)
            .expect("已核对目标");
        if (0..target.app.slots.len()).any(|index| {
            let key = WheelSlotKey::new(wheel, Some(&target.app.process), index);
            self.wheel_runtime_ids
                .get(&key)
                .is_some_and(|&id| self.action_running(id))
        }) {
            self.error = Some("目标布局有动作正在执行，请等动作结束后再确认。".into());
            cx.notify();
            return;
        }
        let process = target.app.process.clone();
        let id = target.id.clone();
        let name = target.name.clone();
        let switch = self.wheel_name.read(cx).text_ref() == source.name.as_str()
            && self.wheel_copy_target.read(cx).text_ref().is_empty();
        if self.commit_wheel_edit(proposed, SaveCheck::LayoutCopy, cx) {
            if switch {
                self.select_wheel(id, cx);
                self.set_wheel_scope(Some(WheelScope::App(process.clone())), cx);
            }
            self.status = format!("已将 {process} 布局套用到“{name}”，呼出组合保持不变。");
        }
    }
}
