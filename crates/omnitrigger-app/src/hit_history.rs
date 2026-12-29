//! 只记录当时的来源。运行编号会跨布局编辑保留，重新核对时还需比对原格。
use super::*;
use crate::wheel_scenes::WheelSlotKey;
use crate::wheels::{WheelDefinition, WheelPosition, WheelSlot};
use std::rc::Rc;

#[cfg(test)]
mod tests;

pub(super) fn finish(hits: &mut VecDeque<Hit>, shortcuts: bool, event: &execution::ExecutionEvent) {
    // 两个执行器各自分配编号。只更新与主执行器回执精确匹配的原行。
    if !shortcuts {
        for hit in hits {
            if hit.route.finish(event) {
                break;
            }
        }
    }
}

pub(crate) struct WheelCell {
    key: WheelSlotKey,
    runtime: u64,
    name: String,
    label: String,
    position: WheelPosition,
    action: uuid::Uuid,
}

fn original<'a>(
    wheels: &'a Wheels,
    key: &WheelSlotKey,
) -> Option<(&'a WheelDefinition, Option<&'a str>, &'a WheelSlot)> {
    let wheel = wheels.wheels.iter().find(|w| w.id == key.wheel_id)?;
    let (process, slots) = match key.application.as_deref() {
        None => (None, &wheel.slots),
        Some(process) => {
            let app = wheel.override_for_process(Some(process))?;
            (Some(app.process.as_str()), &app.slots)
        }
    };
    let slot = slots.get(key.source_index)?;
    // 运行时展示格已移除场景字段，必须回到布局中的原槽位判断。
    slot.scene.is_none().then_some((wheel, process, slot))
}

impl WheelCell {
    pub(crate) fn current<'a>(
        &self,
        view: &'a Workspace,
    ) -> Option<(&'a WheelDefinition, Option<&'a str>, &'a WheelSlot)> {
        if view.wheel_runtime_ids.get(&self.key) != Some(&self.runtime) {
            return None;
        }
        let (wheel, process, slot) = original(&view.wheels, &self.key)?;
        (wheel.name == self.name
            && slot.label == self.label
            && slot.position == Some(self.position)
            && legacy_wheel::legacy_id(&slot.action) == Some(self.action))
        .then_some((wheel, process, slot))
    }

    pub(super) fn layout(&self) -> &str {
        match self.key.application.as_deref() {
            Some("@desktop") => "桌面",
            Some(process) => process,
            None => "通用布局",
        }
    }
}

impl Workspace {
    pub(crate) fn history_cell(
        &self,
        runtime: u64,
        name: &str,
        entry: &WheelSlot,
    ) -> Option<Rc<WheelCell>> {
        if self.test_data || entry.scene.is_some() {
            return None;
        }
        let action = legacy_wheel::legacy_id(&entry.action)?;
        let position = entry.position?;
        let mut keys = self
            .wheel_runtime_ids
            .iter()
            .filter_map(|(k, &id)| (id == runtime).then_some(k));
        let key = keys.next()?;
        let (wheel, _, slot) = original(&self.wheels, key)?;
        if keys.next().is_some() || wheel.name != name || slot != entry {
            return None;
        }
        Some(Rc::new(WheelCell {
            key: key.clone(),
            runtime,
            name: name.into(),
            label: entry.label.clone(),
            position,
            action,
        }))
    }

    pub(crate) fn record_unsubmitted_cell(
        &mut self,
        entry: &WheelSlot,
        label: String,
        cell: Option<Rc<WheelCell>>,
    ) {
        let route = hit_route::Route::for_action(&entry.action, self.test_data);
        if route.status().is_some() {
            self.record_action_hit(Vec::new(), label, HitSource::Wheel, route, cell);
        }
    }

    pub(super) fn hit_details(&self, hit: &Hit, cx: &Context<Self>) -> Div {
        let mut details = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(6.));
        if !hit.caps.is_empty() {
            details = details.child(theme::combo_with_joined_separators(
                &hit.caps,
                CapSize::Small,
            ));
        } else if hit.source == HitSource::Preview {
            details = details.child(caption("界面测试"));
        }
        let mut message = hit.message.as_str();
        if let Some(label) = hit.route.label() {
            if matches!(hit.source, HitSource::Panel | HitSource::Search) {
                message = message
                    .strip_prefix(label)
                    .and_then(|text| text.strip_prefix(" · "))
                    .unwrap_or(message);
            }
            let color = match label {
                "Quicker" | "旧动作包" | "旧命令" => theme::RECORD,
                "EaClip" => theme::ACCENT,
                _ => theme::TEXT_MUTED,
            };
            details = details.child(pill(label, color));
        }
        if let Some(cell) = &hit.cell {
            details = details.child(caption(cell.layout().to_owned()).max_w(px(132.)).truncate());
        }
        details = details.child(
            div()
                .flex_1()
                .flex_basis(px(145.))
                .min_w_0()
                .text_size(px(13.))
                .text_color(rgb(theme::TEXT_SOFT))
                .child(message.to_owned()),
        );
        if let Some(status) = hit.route.status() {
            let color = match status {
                "未提交" | "未确认" => theme::RECORD,
                "已接收" => theme::ACCENT,
                _ => theme::TEXT_MUTED,
            };
            details = details.child(caption(status).text_color(rgb(color)).flex_none());
        }
        if let Some(cell) = hit
            .cell
            .as_ref()
            .filter(|cell| self.can_review_hit_cell(cell))
        {
            let shown = Rc::clone(cell);
            details = details.child(
                small(button(
                    ("review-hit-cell", Rc::as_ptr(cell) as usize),
                    "核对本格",
                    Tone::Secondary,
                    true,
                ))
                .tooltip(theme::text_tooltip(
                    "仅预选这一次触发的旧格。确认后才替换，不重复执行原动作。".into(),
                ))
                .on_click(cx.listener(move |this, _, _, cx| this.review_hit_cell(&shown, cx))),
            );
        }
        details
    }
}
