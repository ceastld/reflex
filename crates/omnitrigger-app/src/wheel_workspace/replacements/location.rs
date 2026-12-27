//! 从替换详情定位原格子。定位不更换或移除动作。
use super::*;
use std::rc::Rc;

/// 固定格按轮盘上的方位核对。旧均分布局使用原槽位序号。
pub(super) fn slot_position(index: usize, slot: &WheelSlot) -> String {
    match slot.position {
        Some(pos) => format!(
            "{} {}/{}",
            crate::wheel_workspace::RING_NAMES[usize::from(pos.ring)],
            pos.sector + 1,
            pos.sectors
        ),
        None => format!("槽位 {}", index + 1),
    }
}

pub(super) fn slot_location(layout: Option<&str>, index: usize, slot: &WheelSlot) -> String {
    let layout = match layout {
        Some("@desktop") => "桌面",
        Some(app) => app,
        None => "通用",
    };
    let position = slot_position(index, slot);
    let scene = slot
        .scene
        .as_ref()
        .map(|name| format!(" · 场景 {name}"))
        .unwrap_or_default();
    format!("{layout} · {position}{scene}")
}

// 同一页的按钮共享一份快照，避免按格子重复复制整套布局。
struct Source {
    wheel: WheelDefinition,
    group: ExternalGroup,
}

impl Source {
    fn matches(&self, wheel: &WheelDefinition, review: &Review, scope: &ReplacementScope) -> bool {
        &self.wheel == wheel
            && self.wheel == review.wheel
            && self.group == review.group
            && &self.group.scope == scope
    }
}

pub(super) fn location_key(
    wheel: &WheelDefinition,
    layout: Option<&str>,
    index: usize,
    slot: &WheelSlot,
) -> Option<WheelSlotKey> {
    // scope_view 在应用布局只展示不带场景的格子。不能跳到同方向的其他动作。
    if layout.is_some() && slot.scene.is_some() {
        return None;
    }
    Some(WheelSlotKey::new(wheel, layout, index))
}

impl Workspace {
    fn can_locate_external(&self, source: &Source) -> bool {
        // open_wheel_slot 会先保存当前格子的名称。只允许从未选中格子的详情页进入。
        if self.wheel_cell.is_some() || self.recording || self.wheels_error.is_some() {
            return false;
        }
        let (Some(panel), Some(index)) = (&self.wheel_replacements, self.selected_wheel_index())
        else {
            return false;
        };
        panel.batch.is_none()
            && panel.review.as_ref().is_some_and(|review| {
                source.matches(
                    &self.wheels.wheels[index],
                    review,
                    &panel.scope(self.wheel_scope.as_ref()),
                )
            })
    }

    pub(super) fn external_locations(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let source = Rc::new(Source {
            wheel: review.wheel.clone(),
            group: review.group.clone(),
        });
        let can_locate = self.can_locate_external(&source);
        let mut panel = stack().child(section_title("涉及的布局与格子"));
        let mut row = 0u64;
        for (layout, slots) in layouts(&review.wheel) {
            for (index, slot) in slots.iter().enumerate() {
                if !review.group.scope.includes(layout, slot) || slot.action != review.group.action
                {
                    continue;
                }
                let scene = slot
                    .scene
                    .as_ref()
                    .map(|name| format!(" · 场景 {name}"))
                    .unwrap_or_default();
                let info = caption(format!(
                    "{} · {} · {}{scene}",
                    layout.unwrap_or("通用"),
                    slot_position(index, slot),
                    slot.label
                ));
                let Some(key) =
                    location_key(&review.wheel, layout, index, slot).filter(|_| can_locate)
                else {
                    panel = panel.child(info.w_full().overflow_hidden());
                    continue;
                };
                let source = Rc::clone(&source);
                let label = slot.label.clone();
                let locate = small(button(
                    ("external-locate", row),
                    "定位",
                    Tone::Secondary,
                    true,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.can_locate_external(&source) {
                        this.open_wheel_slot(key.clone(), &label, cx);
                    }
                }));
                panel = panel.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(info.flex_1().min_w_0())
                        .child(locate.flex_none()),
                );
                row += 1;
            }
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheel_workspace::{convert_to_positions, wheel_slot_view_location};

    #[test]
    fn fixed_positions_show_the_sector_instead_of_the_list_index() {
        let mut slot = Wheels::default().wheels.remove(0).slots.remove(0);
        slot.position = None;
        assert_eq!(slot_position(4, &slot), "槽位 5");
        slot.position = Some(crate::wheels::WheelPosition {
            ring: 0,
            sector: 5,
            sectors: 8,
            half_step: false,
        });
        assert_eq!(slot_position(4, &slot), "内圈 6/8");
    }

    fn wheel() -> WheelDefinition {
        let mut wheel = Wheels::default().wheels.remove(0);
        convert_to_positions(&mut wheel);
        wheel.slots[0].action = ActionSpec::External(ExternalAction {
            provider: "测试工具".into(),
            command: CommandAction {
                program: r"C:\Tools\Example\runner.exe".into(),
                args: Vec::new(),
                working_directory: None,
            },
            disabled_reason: None,
        });
        wheel.slots[1].label = wheel.slots[0].label.clone();
        wheel.slots[1].action = wheel.slots[0].action.clone();
        let mut scene = wheel.slots[0].clone();
        scene.scene = Some("浏览".into());
        wheel.slots.push(scene);
        wheel
            .copy_layout_to_application(None, "Chrome.exe")
            .unwrap();
        wheel
    }

    #[test]
    fn matching_calls_keep_hidden_scene_keys_and_exclude_different_inputs() {
        let mut wheel = wheel();
        let call = ActionSpec::Invoke(omnitrigger_actions::ActionCall {
            package_id: "example.history".into(),
            action_id: "show".into(),
            action_version: 1,
            input: serde_json::json!({"profile": "original"}),
        });
        for slots in [&mut wheel.slots, &mut wheel.app_overrides[0].slots] {
            for index in [0, 1, 4] {
                slots[index].action.clone_from(&call);
            }
        }
        let ActionSpec::Invoke(other) = &mut wheel.slots[1].action else {
            panic!()
        };
        other.input["profile"] = "other".into();
        wheel.app_overrides[0].slots[0].label = "另一个名字".into();
        let cells: Vec<_> = matching_cells(&wheel, &call).collect();
        assert_eq!(
            cells.iter().copied().map(Cell::key).collect::<Vec<_>>(),
            [(0, 0), (0, 4), (1, 0), (1, 1), (1, 4)]
        );
        let hidden = cells[4];
        assert_eq!(
            hidden.runtime_key(&wheel),
            Some(WheelSlotKey::new(&wheel, Some("Chrome.exe"), 4))
        );
        assert_eq!(
            hidden.description(&wheel).as_deref(),
            Some("Chrome.exe · 内圈 1/4 · 场景 浏览")
        );
        hidden.get_mut(&mut wheel).unwrap().action = ActionSpec::Notification;
        assert_eq!(wheel.app_overrides[0].slots[0].action, call);
        assert_eq!(matching_cells(&wheel, &call).count(), 4);
    }

    #[test]
    fn preserves_original_indices_and_never_exposes_hidden_application_scenes() {
        let wheel = wheel();
        let app = &wheel.app_overrides[0];
        let resolve = |layout, index, slot: &WheelSlot| {
            let key = location_key(&wheel, layout, index, slot)?;
            wheel_slot_view_location(&wheel, &key, &slot.label, &Default::default())
        };
        assert_eq!(resolve(None, 0, &wheel.slots[0]), Some((None, (0, 0))));
        assert_eq!(
            resolve(Some(&app.process), 1, &app.slots[1]),
            Some((Some(WheelScope::App(app.process.clone())), (0, 1)))
        );
        let scene = app.slots.len() - 1;
        assert!(location_key(&wheel, Some(&app.process), scene, &app.slots[scene]).is_none());
        assert_eq!(
            resolve(None, scene, &wheel.slots[scene]),
            Some((Some(WheelScope::Scene("浏览".into())), (0, 0)))
        );
    }

    #[test]
    fn stale_wheel_group_or_scope_prevents_navigation() {
        let wheel = wheel();
        let scope = ReplacementScope::All;
        let source = Source {
            group: scope.external_groups(&wheel).remove(0),
            wheel: wheel.clone(),
        };
        let mut review = Review {
            wheel: wheel.clone(),
            group: source.group.clone(),
            choice: None,
        };
        assert!(source.matches(&wheel, &review, &scope));
        let mut changed = wheel.clone();
        changed.slots[2].label = "另一个动作".into();
        assert!(!source.matches(&changed, &review, &scope));
        assert!(!source.matches(&wheel, &review, &ReplacementScope::Current(None)));
        review.group.count += 1;
        assert!(!source.matches(&wheel, &review, &scope));
    }
}
