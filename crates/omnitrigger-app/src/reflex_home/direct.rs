//! 在更换旧剪贴板快捷键时，可另行确认同一轮盘的日常入口。方案本身无权写轮盘。
use super::{detail_line, Preview};
use crate::{
    button, eaclip::Verb, plugins::PluginActionRef, settings, small, theme,
    wheels::WheelDefinition, ActionSpec, Tone, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div};

#[cfg(test)]
mod tests;

#[derive(PartialEq, Eq)]
pub(super) struct Plan {
    source: WheelDefinition,
    original: ActionSpec,
    clips: usize,
    menus: usize,
}

fn direct(verb: Verb) -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(verb))
}

fn legacy_menu(action: &ActionSpec) -> bool {
    let ActionSpec::External(entry) = action else {
        return false;
    };
    let [arg] = entry.command.args.as_slice() else {
        return false;
    };
    let path = std::path::Path::new(&entry.command.program);
    entry.disabled_reason.is_none()
        && entry.command.working_directory.is_none()
        && entry.provider.eq_ignore_ascii_case("Quicker")
        && path.is_absolute()
        && path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new("QuickerStarter.exe")))
        && arg.strip_prefix("quicker:runaction:").is_some_and(|id| {
            id.len() == 36 && uuid::Uuid::parse_str(id).is_ok_and(|value| !value.is_nil())
        })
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
        let mut clips = 0;
        let mut menus = 0;
        let mut menu = None;
        let mut ambiguous = false;
        for slot in wheel
            .slots
            .iter()
            .chain(wheel.app_overrides.iter().flat_map(|app| &app.slots))
        {
            if slot.label == "剪贴板" && slot.action == *old {
                clips += 1;
            } else if slot.label == "文件菜单" && legacy_menu(&slot.action) {
                ambiguous |= menu.is_some_and(|previous| previous != &slot.action);
                menu = Some(&slot.action);
                menus += 1;
            }
        }
        (clips > 0).then(|| Self {
            source: wheel.clone(),
            original: old.clone(),
            clips,
            menus: if ambiguous { 0 } else { menus },
        })
    }

    fn apply(&self, wheel: &mut WheelDefinition, old: &ActionSpec) -> Result<(), String> {
        if wheel != &self.source || old != &self.original {
            return Err("原轮盘或剪贴板动作已变化，请重新核对。".into());
        }
        for slot in wheel.slots.iter_mut().chain(
            wheel
                .app_overrides
                .iter_mut()
                .flat_map(|app| &mut app.slots),
        ) {
            if slot.label == "剪贴板" && slot.action == *old {
                slot.action = direct(Verb::ClipToggle);
            } else if self.menus > 0 && slot.label == "文件菜单" && legacy_menu(&slot.action) {
                slot.action = direct(Verb::FileMenu);
            }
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

    fn save_direct_wheel(&mut self, plan: &Plan, cx: &mut Context<Self>) -> Result<(), String> {
        if self.recording
            || self.home.trial.is_some()
            || self.home.job.is_some()
            || self.wheels_error.is_some()
        {
            return Err("请先结束录制、试按或检查轮盘配置。".into());
        }
        let stale = "方案已改变，请重新核对。";
        let preview = self.home.draft.as_ref().ok_or(stale)?;
        preview.verify(self.triggers.bindings())?;
        let old = self.original_clip(preview).ok_or(stale)?;
        self.eaclip_verb(&PluginActionRef::eaclip(Verb::ClipToggle))?;
        if plan.menus > 0 {
            self.eaclip_verb(&PluginActionRef::eaclip(Verb::FileMenu))?;
        }
        let mut next = self.wheels.clone();
        let wheel = next
            .wheels
            .iter_mut()
            .find(|w| w.id == plan.source.id)
            .ok_or(stale)?;
        plan.apply(wheel, old)?;
        next.save_layout_copy(
            &settings::path(),
            &self.wheels,
            &self.wheel_scenes,
            self.triggers.bindings(),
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
        let ready = setup.is_none()
            && self.home.trial.is_none()
            && !self.recording
            && self.home.job.is_none()
            && self.wheels_error.is_none();
        let mut has_action = setup.is_some();
        row = row.children(setup);
        for (index, wheel) in self.wheels.wheels.iter().enumerate() {
            let Some(plan) = Plan::new(wheel, old) else {
                continue;
            };
            has_action = true;
            let mut summary = format!("「{}」剪贴板 {} 格", wheel.name, plan.clips);
            if plan.menus > 0 {
                summary.push_str(&format!("、外部文件菜单 {} 格", plan.menus));
            }
            summary.push_str("。包含应用布局和场景，保留原位。");
            let count = plan.clips + plan.menus;
            let apply = small(button(
                ("direct-wheel", index),
                format!("单独替换 {count} 格"),
                Tone::Secondary,
                ready,
            ))
            .when(ready, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    this.home.notice = Some(match this.save_direct_wheel(&plan, cx) {
                        Ok(()) => format!("轮盘已直连 EaClip，共 {count} 格。快捷键仍待确认。"),
                        Err(e) => e,
                    });
                    cx.notify();
                }))
            });
            row = row.child(detail_line(summary, theme::TEXT)).child(
                div().flex().items_center().gap(px(8.)).child(apply.flex_none())
                    .child(detail_line("改用日常 EaClip，停用这些格子的旧参数。轮盘单独保存，撤销快捷键不影响轮盘。", theme::TEXT_SOFT)));
        }
        has_action.then_some(row)
    }
}
