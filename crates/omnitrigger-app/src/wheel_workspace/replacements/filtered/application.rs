//! 原布局上做取舍，最后才截取选中的应用。范围外的动作不会进入独立轮盘。
use super::*;

impl Draft {
    pub(super) fn application(&self) -> Option<&str> {
        let ReplacementScope::Current(Some(WheelScope::App(process))) = &self.scope else {
            return None;
        };
        self.source
            .app_overrides
            .iter()
            .find(|app| app.process == *process)
            .map(|app| app.process.as_str())
    }

    pub(super) fn other_external_count(&self) -> usize {
        if self.scope == ReplacementScope::All {
            return 0;
        }
        layouts(&self.source)
            .map(|(layout, slots)| {
                slots
                    .iter()
                    .filter(|slot| {
                        matches!(slot.action, ActionSpec::External(_))
                            && !self.scope.includes(layout, slot)
                    })
                    .count()
            })
            .sum()
    }

    pub(super) fn package_count(&self) -> usize {
        layouts(&self.source)
            .map(|(layout, slots)| {
                slots
                    .iter()
                    .filter(|slot| {
                        matches!(slot.action, ActionSpec::Invoke(_))
                            && self.scope.includes(layout, slot)
                    })
                    .count()
            })
            .sum()
    }

    pub(super) fn identity(
        &self,
        only: bool,
        wheels: &Wheels,
        bindings: &[Binding],
    ) -> Result<(String, String), String> {
        let base = if only {
            let app = self.application().ok_or("请先选择一个完整的应用布局。")?;
            if app.eq_ignore_ascii_case("chrome.exe") {
                "Chrome"
            } else if app.eq_ignore_ascii_case("@desktop") {
                "桌面"
            } else {
                app
            }
        } else {
            &self.source.name
        };
        filtered_identity(wheels, bindings, base)
    }

    pub(super) fn set_app_only(
        &mut self,
        only: bool,
        wheels: &Wheels,
        bindings: &[Binding],
    ) -> Result<(), String> {
        if !matches!(self.step, Step::Select) || self.application().is_none() {
            return Err("请在应用布局的筛选首页选择副本范围。".into());
        }
        if !wheels.wheels.contains(&self.source) {
            return Err("原轮盘已变化，请重新筛选。".into());
        }
        let (id, name) = self.identity(only, wheels, bindings)?;
        if id != self.id {
            return Err("可用轮盘标识已变化，请重新筛选。".into());
        }
        self.name = name;
        self.app_only = only;
        self.refresh_quick();
        Ok(())
    }

    pub(super) fn retain_application(&self, copy: &mut WheelDefinition) -> Result<(), String> {
        let process = self.application().ok_or("所选应用已不存在，请重新筛选。")?;
        copy.app_overrides.retain(|app| app.process == process);
        if copy.app_overrides.len() != 1 {
            return Err("应用布局已变化，请重新筛选。".into());
        }
        copy.slots = Wheels::default().wheels.remove(0).slots;
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn filtering_wheel(&self) -> bool {
        self.wheel_replacements
            .as_ref()
            .is_some_and(|panel| panel.filtered.is_some())
    }

    pub(crate) fn filtered_preview(&self) -> Option<&WheelDefinition> {
        let draft = self.wheel_replacements.as_ref()?.filtered.as_ref()?;
        if !matches!(draft.step, Step::Review | Step::Remaining { .. }) {
            return None;
        }
        draft.preview.as_ref()
    }

    pub(crate) fn start_application_copy(&mut self, cx: &mut Context<Self>) {
        if self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
            || self.wheel_replacements.is_some()
            || self.wheel_layout_copy.is_some()
            || self.wheel_reset_pending.is_some()
            || self.wheel_preview.is_some()
            || self.chrome_picker.is_some()
        {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(app @ WheelScope::App(_)) = self.wheel_scope_for(&self.wheels.wheels[index])
        else {
            return;
        };
        let scope = ReplacementScope::Current(Some(app));
        let bindings = self.triggers.bindings();
        let result = (|| {
            let mut draft = Draft::new(&self.wheels, index, scope, bindings)?;
            draft.set_app_only(true, &self.wheels, bindings)?;
            draft.direct = true;
            Rc::make_mut(&mut draft.quick).visible = true;
            let count = draft.preselect(
                PresetKind::Native,
                &Catalog::new(&self.wheels, bindings).for_filter(draft.search_site),
                &self.wheel_scenes,
                |action| self.replacement_unavailable(action).is_none(),
            )?;
            Ok((draft, count))
        })();
        match result {
            Ok((draft, count)) => {
                self.wheel_replacements = Some(ReplacementPanel {
                    filtered: Some(draft),
                    ..Default::default()
                });
                self.wheel_scope_open = false;
                self.wheel_hover = None;
                self.process_picker.close(cx);
                self.smooth_scroll.cancel("wheel-editor-content");
                self.smooth_scroll.reset(quick::SCROLL);
                self.reset_external_scroll();
                self.error = None;
                self.status = format!("已按格名预选 {count} 格内置动作。可撤销，未选格默认保留。");
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn set_filtered_app_only(&mut self, only: bool, cx: &mut Context<Self>) {
        if self.recording || self.wheel_cell.is_some() || self.wheels_error.is_some() {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &mut self.wheel_replacements else {
            return;
        };
        let scope = panel.scope(self.wheel_scope.as_ref());
        let Some(draft) = &mut panel.filtered else {
            return;
        };
        if draft.scope != scope
            || self.wheels.wheels.get(index) != Some(&draft.source)
            || draft.app_only == only
            || !matches!(draft.step, Step::Select)
        {
            return;
        }
        self.error = draft
            .set_app_only(only, &self.wheels, self.triggers.bindings())
            .err();
        self.reset_external_scroll();
        cx.notify();
    }
}
