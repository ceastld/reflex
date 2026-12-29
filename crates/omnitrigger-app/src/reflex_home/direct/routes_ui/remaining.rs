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
    for (process, slots) in std::iter::once((None, &wheel.slots)).chain(applications) {
        let Some(positions) = layouts.get(&process) else {
            continue;
        };
        for slot in slots.iter().filter(|slot| slot.scene.is_none()) {
            let ActionSpec::External(entry) = &slot.action else {
                continue;
            };
            if !crate::legacy_wheel::quicker_launcher(entry) {
                continue;
            }
            let state = usize::from(entry.disabled_reason.is_some());
            before[state] += 1;
            if !slot.position.is_some_and(|p| positions.contains(&p)) {
                remaining[state] += 1;
            }
        }
    }
    let [enabled, disabled] = before;
    let [enabled_left, disabled_left] = remaining;
    (enabled + disabled > 0).then(|| {
        format!("原方案布局内的 Quicker 普通格 · 启用 {enabled} → {enabled_left}，停用 {disabled} → {disabled_left}")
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
                format!("原方案布局内的 Quicker 普通格 · {expected}")
            );
        }
        let mut stale = extra;
        stale.position.half_step = false;
        assert_eq!(summary(&change, &[&stale]), summary(&change, &[]));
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
        let mut slots = vec![
            slot("Quicker", clipboard(serde_json::json!({}))),
            slot("Quicker", ActionSpec::Command(launcher().command)),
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
            "原方案布局内的 Quicker 普通格 · 启用 1 → 1，停用 0 → 0"
        );
    }
}
