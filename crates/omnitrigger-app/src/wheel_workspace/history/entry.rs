//! 在当前旧格直接打开更换核对页，不运行旧动作，也不在选中时写入。
use super::*;
use crate::{button, small, Tone};
use gpui::{div, prelude::*, Div};

#[derive(PartialEq, Eq)]
struct Entry {
    wheel: String,
    cell: (u8, u8),
    scope: Option<WheelScope>,
    slot: WheelSlot,
    verb: Verb,
}

impl Workspace {
    fn legacy_entry(&self, slot: &WheelSlot) -> Option<Entry> {
        if self.test_data
            || self.recording
            || self.wheels_error.is_some()
            || self.wheel_replacing
            || self.wheel_moving
            || self.legacy_close_requested
            || self.wheel_history_change.is_some()
        {
            return None;
        }
        let verb = recognize(slot)?;
        Some(Entry {
            wheel: self.wheel_selected.clone()?,
            cell: self.wheel_cell?,
            scope: self.wheel_scope.clone(),
            slot: slot.clone(),
            verb,
        })
    }

    pub(crate) fn legacy_slot_entry(
        &self,
        slot: &WheelSlot,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let entry = self.legacy_entry(slot)?;
        let title = format!("改用 EaClip {}…", entry.verb.wheel_label());
        Some(
            div().flex().child(
                small(button(
                    "connect-old-wheel-slot",
                    title,
                    Tone::Primary,
                    can_edit,
                ))
                .when(can_edit, |el| {
                    el.on_click(
                        cx.listener(move |this, _, _, cx| this.open_legacy_entry(&entry, cx)),
                    )
                }),
            ),
        )
    }

    fn open_legacy_entry(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some(view) = self.wheel_view() else {
            return;
        };
        let (ring, sector) = entry.cell;
        let Some(index) = slot_at(&view, ring, sector) else {
            return;
        };
        let slot = &view.slots[index];
        if view.id != entry.wheel || self.legacy_entry(slot).as_ref() != Some(entry) {
            return;
        }
        if self.wheel_slot_label.read(cx).text().trim() != slot.label {
            self.error = Some("格名已编辑，请先完成改名，再核对要更换的动作。".into());
            cx.notify();
            return;
        }
        // 确认页也提供插件准备入口，即使旧程序已卸载也能核对。
        let action = ActionSpec::Plugin(PluginActionRef::eaclip(entry.verb));
        self.set_wheel_replacing(true, cx);
        self.review_history_change(&action, entry.cell, cx);
    }
}

#[cfg(test)]
mod tests;
