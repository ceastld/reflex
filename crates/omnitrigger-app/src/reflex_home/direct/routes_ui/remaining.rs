use super::*;

/// 基准始终是原方案涉及的布局。额外勾选也只按原布局和完整方位扣除一次。
pub(super) fn summary(change: &routes::Change, selected: &[&routes::Row]) -> Option<String> {
    let mut layouts: BTreeMap<_, Vec<_>> = change
        .rows
        .iter()
        .map(|row| (row.process.as_deref(), Vec::new()))
        .collect();
    for row in selected.iter().filter(|row| !row.added) {
        if let Some(positions) = layouts.get_mut(&row.process.as_deref()) {
            positions.push(row.position);
        }
    }

    let wheel = &change.before;
    let applications = wheel
        .app_overrides
        .iter()
        .map(|app| (Some(app.process.as_str()), &app.slots));
    let mut before = [0usize; 2];
    let mut remaining = [0usize; 2];
    let mut commands = 0;
    for (process, slots) in std::iter::once((None, &wheel.slots)).chain(applications) {
        let Some(positions) = layouts.get(&process) else {
            continue;
        };
        for slot in slots.iter().filter(|slot| slot.scene.is_none()) {
            if !crate::legacy_wheel::calls_quicker(&slot.action) {
                continue;
            }
            let state = usize::from(matches!(
                &slot.action, ActionSpec::External(entry) if entry.disabled_reason.is_some()
            ));
            before[state] += 1;
            if matches!(slot.action, ActionSpec::Command(_)) {
                // 手填命令只计入依赖，不属于本批可替换的旧格。
                commands += 1;
            } else if slot.position.is_some_and(|p| positions.contains(&p)) {
                continue;
            }
            remaining[state] += 1;
        }
    }
    let [enabled, disabled] = before;
    let [enabled_left, disabled_left] = remaining;
    (enabled + disabled > 0).then(|| {
        let mut text = format!("本批布局内的 Quicker 普通格 · 启用 {enabled} → {enabled_left}，停用 {disabled} → {disabled_left}");
        if commands > 0 {
            text.push_str(&format!(" · {commands} 格手填命令需逐格核对"));
        }
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        reflex_home::direct::tests::{clipboard, menu, slot},
        wheels::{WheelApplicationOverride, WheelPosition, Wheels},
    };

    fn row(process: Option<&str>, sector: u8, route: Route) -> routes::Row {
        routes::Row {
            process: process.map(str::to_owned),
            label: "同名".into(),
            position: WheelPosition {
                ring: 1,
                sector,
                sectors: 8,
                half_step: true,
            },
            added: false,
            route,
        }
    }

    fn launcher() -> crate::external_action::ExternalAction {
        let mut entry = menu();
        if !cfg!(windows) {
            entry.command.program = "/synthetic/QuickerStarter.exe".into();
        }
        entry
    }

    #[test]
    fn selected_and_extra_rows_only_remove_the_exact_ordinary_positions() {
        let common = row(None, 0, Route::OpenLinks);
        let clear = row(Some("@desktop"), 0, Route::ClearDisabledHide);
        let extra = row(Some("@desktop"), 1, Route::ClearDesktopPage);
        let mut wheel = Wheels::default().wheels.remove(0);
        let mut active = slot("同名", ActionSpec::External(launcher()));
        active.position = Some(common.position);
        wheel.slots = vec![active.clone()];
        let mut hidden = launcher();
        hidden.disabled_reason = Some("PRIVATE".into());
        let mut disabled = slot("同名", ActionSpec::External(hidden));
        disabled.position = Some(clear.position);
        let mut page = active.clone();
        page.position = Some(extra.position);
        let mut scene = page.clone();
        scene.scene = Some("work".into());
        wheel.app_overrides = vec![
            WheelApplicationOverride {
                process: "@desktop".into(),
                slots: vec![disabled, page, scene],
            },
            WheelApplicationOverride {
                process: "other.exe".into(),
                slots: vec![active],
            },
        ];
        let change = routes::Change {
            after: wheel.clone(),
            before: wheel,
            rows: vec![common.clone(), clear.clone()],
        };
        for (selected, expected) in [
            (vec![], "启用 2 → 2，停用 1 → 1"),
            (vec![&common], "启用 2 → 1，停用 1 → 1"),
            (vec![&clear], "启用 2 → 2，停用 1 → 0"),
            (
                vec![&common, &clear, &extra, &extra],
                "启用 2 → 0，停用 1 → 0",
            ),
        ] {
            assert_eq!(
                summary(&change, &selected).unwrap(),
                format!("本批布局内的 Quicker 普通格 · {expected}")
            );
        }
        let mut stale = extra;
        stale.position.half_step = false;
        assert_eq!(summary(&change, &[&stale]), summary(&change, &[]));
    }

    #[test]
    fn manual_quicker_commands_remain_enabled_after_all_offered_replacements() {
        let mut wheel = Wheels::default().wheels.remove(0);
        let mut command = launcher().command;
        command.args[0] = "quicker:runaction:12345678-1234-4abc-8def-0123456789ac".into();
        let mut disabled = launcher();
        disabled.disabled_reason = Some("PRIVATE".into());
        wheel.slots = vec![
            slot("文件菜单", ActionSpec::External(launcher())),
            slot("剪贴板", ActionSpec::Command(command)),
            slot("停用", ActionSpec::External(disabled)),
        ];
        crate::wheel_workspace::position_slots(&mut wheel.slots);
        let mut trigger = crate::settings::defaults().remove(0);
        trigger.enabled = true;
        trigger.action = ActionSpec::ShowWheel(crate::wheels::WheelActionRef {
            wheel_id: wheel.id.clone(),
        });
        let bindings = [trigger];
        let excluded = Default::default();
        let entries = routes::list(&wheel, &bindings, &excluded);
        let change = routes::plan(&wheel, &bindings, &excluded, &entries).unwrap();
        assert_eq!(change.rows.len(), 1);
        assert_eq!(change.rows[0].route, Route::EaClip(Verb::FileMenu));
        assert_eq!(change.after.slots[1..], wheel.slots[1..]);
        assert_eq!(
            summary(&change, &[&change.rows[0]]).unwrap(),
            "本批布局内的 Quicker 普通格 · 启用 2 → 1，停用 1 → 1 · 1 格手填命令需逐格核对"
        );
    }

    #[test]
    fn launcher_with_arguments_counts_without_becoming_a_migration_candidate() {
        let mut add = row(Some("Chrome.EXE"), 0, Route::EaClip(Verb::FileMenu));
        add.added = true;
        let mut wheel = Wheels::default().wheels.remove(0);
        let mut fake = launcher();
        fake.provider = "Other".into();
        let mut renamed = launcher();
        renamed.command.program.push_str(".bak");
        let mut relative = launcher();
        relative.command.program = "QuickerStarter.exe".into();
        let mut custom_command = launcher().command;
        custom_command.args.push("PRIVATE".into());
        let mut slots = vec![
            slot("Quicker", clipboard(serde_json::json!({}))),
            slot("Quicker", ActionSpec::Command(custom_command)),
        ];
        for entry in [fake, renamed, relative] {
            slots.push(slot("Quicker", ActionSpec::External(entry)));
        }
        wheel.app_overrides = vec![WheelApplicationOverride {
            process: "Chrome.EXE".into(),
            slots,
        }];
        let mut change = routes::Change {
            before: wheel.clone(),
            after: wheel,
            rows: vec![add.clone()],
        };
        assert_eq!(summary(&change, &[&add]), None);
        let mut custom = launcher();
        custom.provider = " qUiCkEr ".into();
        assert!(crate::legacy_wheel::quicker_launcher(&custom));
        assert!(legacy_id(&ActionSpec::External(custom.clone())).is_none());
        custom.provider = "QUICKER".into();
        custom.command.args.push("PRIVATE".into());
        let action = ActionSpec::External(custom);
        assert!(legacy_id(&action).is_none());
        let mut original = slot("其他", action);
        original.position = Some(add.position);
        change.before.app_overrides[0].slots.push(original);
        assert_eq!(
            summary(&change, &[&add]).unwrap(),
            "本批布局内的 Quicker 普通格 · 启用 1 → 1，停用 0 → 0"
        );
    }
}
