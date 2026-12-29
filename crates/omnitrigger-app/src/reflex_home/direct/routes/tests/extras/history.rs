use super::*;
use crate::{
    reflex_home::direct::{
        routes::tests::collection_and_extras,
        tests::{clipboard, menu},
    },
    wheels::WheelActionRef,
};

fn source() -> WheelDefinition {
    let mut wheel = collection_and_extras();
    let mut clip = menu();
    clip.command.args[0] = "quicker:runaction:12345678-1234-4abc-8def-0123456789cd".into();
    for slots in std::iter::once(&mut wheel.slots)
        .chain(wheel.app_overrides.iter_mut().map(|app| &mut app.slots))
    {
        slots[2].action = ActionSpec::External(menu());
        slots[3].action = ActionSpec::External(clip.clone());
    }
    wheel
}

fn proposal(wheel: &WheelDefinition, chrome_only: bool) -> (Change, [settings::Binding; 1]) {
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    let bindings = [binding];
    let none = ExcludedApplications::default();
    let entries: Vec<_> = candidates(wheel, &bindings, &none)
        .into_iter()
        .filter(|c| {
            matches!(
                c.row.route,
                Route::EaClip(Verb::CollectCopy | Verb::SavePageLink | Verb::SaveSelectedLink)
            ) && (!chrome_only || c.row.process.as_deref() == Some("Chrome.EXE"))
        })
        .map(|c| c.entry)
        .collect();
    (plan(wheel, &bindings, &none, &entries).unwrap(), bindings)
}

fn history(rows: &[Row]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter_map(|(i, row)| {
            matches!(row.route, Route::EaClip(Verb::FileMenu | Verb::ClipToggle)).then_some(i)
        })
        .collect()
}

#[test]
fn chrome_history_extras_are_opt_in_and_replace_only_exact_original_slots() {
    let wheel = source();
    let (change, bindings) = proposal(&wheel, true);
    let none = ExcludedApplications::default();
    let mut extra = change.extras(&bindings, &none);
    assert!(extra.selected.is_empty());
    assert!(extra
        .rows
        .iter()
        .all(|row| row.process.as_deref() == Some("Chrome.EXE")));
    let indices = history(&extra.rows);
    assert_eq!(indices.len(), 2);
    let mut expected = wheel.clone();
    for i in indices {
        extra.selected.insert(i);
        let mut picks = Picks {
            skipped: (0..change.rows.len()).collect(),
            extra: Some(extra.clone()),
            ..Default::default()
        };
        let slots = &mut expected.app_overrides[0].slots;
        match extra.rows[i].route {
            Route::EaClip(Verb::FileMenu) => slots[2].action = direct(Verb::FileMenu),
            Route::EaClip(Verb::ClipToggle) => slots[3].action = direct(Verb::ClipToggle),
            _ => unreachable!(),
        }
        assert_eq!(
            change.picked(&picks, &bindings, &none).unwrap().after,
            expected
        );
        picks.extra.as_mut().unwrap().rows[i].position.half_step ^= true;
        assert!(change.picked(&picks, &bindings, &none).is_err());
    }
    assert_eq!(change.before, wheel);
}

#[test]
fn twelve_manual_history_choices_do_not_expand_or_hide_the_twenty_two_quick_picks() {
    let (change, bindings) = proposal(&source(), false);
    let none = ExcludedApplications::default();
    let mut extra = change.extras(&bindings, &none);
    let indices = history(&extra.rows);
    assert_eq!(indices.len(), 12);
    extra.selected.extend(&indices);
    let mut picks = change.quick_picks(extra).unwrap();
    let saved = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(saved.counts(), (22, 0, 0));
    assert!(history(&saved.rows).is_empty());
    picks
        .extra
        .as_mut()
        .unwrap()
        .selected
        .extend(&indices[..10]);
    assert_eq!(
        change.picked(&picks, &bindings, &none).unwrap().counts(),
        (32, 0, 0)
    );
    picks.extra.as_mut().unwrap().selected.insert(indices[10]);
    assert!(change
        .picked(&picks, &bindings, &none)
        .unwrap_err()
        .contains("32"));
}

#[test]
fn history_extras_reject_packages_commands_additions_shadows_and_ambiguous_calls() {
    for case in 0..5 {
        let mut wheel = source();
        let slots = &mut wheel.app_overrides[0].slots;
        match case {
            0 => {
                slots[2].action = ActionSpec::Command(menu().command);
                slots[3].action = clipboard(json!({}));
            }
            1 => slots.truncate(2),
            2 => {
                slots[2].scene = Some("work".into());
                let mut shadow = slots[3].clone();
                shadow.scene = Some("work".into());
                shadow.label = "其他入口".into();
                shadow.action = ActionSpec::Notification;
                slots.push(shadow);
            }
            3 => {
                let mut disabled = menu();
                disabled.disabled_reason = Some("已停用".into());
                slots[2].action = ActionSpec::External(disabled);
                let ActionSpec::External(clip) = &mut slots[3].action else {
                    panic!()
                };
                clip.command.args.push("extra".into());
            }
            _ => {
                // 另一布局不同用途的停用格仍共用文件菜单编号，剪贴板也有不同参数。
                let mut alias = menu();
                alias.disabled_reason = Some("已停用".into());
                wheel.app_overrides[4].slots[5].action = ActionSpec::External(alias);
                let ActionSpec::External(clip) = &mut wheel.slots[3].action else {
                    panic!()
                };
                clip.command.args.push("extra".into());
            }
        }
        let (change, bindings) = proposal(&wheel, true);
        let extra = change.extras(&bindings, &Default::default());
        assert!(history(&extra.rows).is_empty(), "case {case}");
    }
}
