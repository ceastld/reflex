use super::*;

fn collections(wheel: &WheelDefinition, bindings: &[settings::Binding]) -> Change {
    let none = ExcludedApplications::default();
    let mut request = list(wheel, bindings, &none);
    request.retain(|item| {
        matches!(
            item["wheel_route"]["action"].as_str(),
            Some("collect-copy" | "save-page-link" | "save-selected-link")
        )
    });
    request.reverse();
    plan(wheel, bindings, &none, &request).unwrap()
}

#[test]
fn extras_start_empty_and_preserve_both_collection_alternatives_after_clearing() {
    let mut wheel = collection_and_extras();
    wheel.app_overrides[1].slots.swap(0, 1);
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let change = collections(&wheel, &bindings);
    let mut extra = change.extras(&bindings, &none);
    assert!(extra.selected.is_empty());
    assert_eq!(Row::counts(&extra.rows), (11, 0, 1));
    let (page, mode) = extra.alternate_page.unwrap();
    assert_eq!(mode, Route::ClearDesktopPage);
    assert_eq!(extra.rows[page].route, Route::EaClip(Verb::SaveTypedLink));
    extra.selected.insert(page);
    extra.switch_page(page);
    assert!(extra.selected.is_empty());
    assert_eq!(extra.rows[page].route, Route::ClearDesktopPage);
    assert_eq!(Row::counts(&extra.rows), (10, 0, 2));
    assert_eq!(
        extra
            .rows
            .iter()
            .filter(|r| r.route == Route::EditWheel)
            .count(),
        6
    );
    assert_eq!(
        extra
            .rows
            .iter()
            .filter(|r| r.route == Route::EaClip(Verb::OpenFavorites))
            .count(),
        4
    );
    let mut picks = Picks {
        extra: Some(extra.clone()),
        ..Picks::default()
    };
    assert_eq!(change.picked(&picks, &bindings, &none).unwrap(), change);
    extra.selected.extend(0..extra.rows.len());
    picks.extra = Some(extra);
    picks.alternatives = (0..change.rows.len())
        .filter_map(|i| Some((i, change.alternative(i)?)))
        .collect();
    let effective = change.effective_rows(&picks);
    assert_eq!(picks.selected_rows(&effective).len(), 11);
    assert_eq!(picks.all_selected(&effective).len(), 23);
    let saved = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(saved.counts(), (21, 0, 2));
    assert!(picks
        .all_selected(&effective)
        .iter()
        .all(|row| saved.rows.contains(row)));
    let desktop = &saved.after.app_overrides[1].slots;
    assert_eq!(desktop.len(), 5);
    assert_eq!(desktop[0].action, plugin(Verb::SaveSelectedFiles));
    assert_eq!(
        desktop[0].position,
        wheel.app_overrides[1].slots[1].position
    );
    assert_eq!(desktop[3].action, ActionSpec::EditWheel {});
    assert_eq!(desktop[4].action, plugin(Verb::OpenFavorites));
    assert_eq!(saved.after.slots[0].action, plugin(Verb::CollectSelection));
    assert_eq!(change, collections(&wheel, &bindings));
}

#[test]
fn extras_stay_in_the_proposed_layout_and_never_reuse_a_skipped_position() {
    let wheel = collection_and_extras();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let entries = list(&wheel, &bindings, &none);
    let note = entries
        .iter()
        .find(|item| {
            let route = &item["wheel_route"];
            route["action"] == "new-note" && route["process"] == "Chrome.EXE"
        })
        .unwrap();
    let change = plan(&wheel, &bindings, &none, std::slice::from_ref(note)).unwrap();
    let mut extra = change.extras(&bindings, &none);
    assert_eq!(extra.rows.len(), 1);
    assert_eq!(extra.rows[0].process.as_deref(), Some("Chrome.EXE"));
    assert_eq!(extra.rows[0].route, Route::EditWheel);
    extra.selected.insert(0);
    let mut picks = Picks {
        extra: Some(extra),
        ..Picks::default()
    };
    let both = change.picked(&picks, &bindings, &none).unwrap();
    assert_eq!(both.rows[0].route, Route::EditWheel);
    assert_eq!(both.rows[1].route, Route::EaClip(Verb::NewNote));
    picks.skipped.insert(0);
    let mut expected = wheel.clone();
    let edit = &mut expected.app_overrides[0].slots[4];
    edit.label = "编辑轮盘".into();
    edit.action = ActionSpec::EditWheel {};
    assert_eq!(
        change.picked(&picks, &bindings, &none).unwrap().after,
        expected
    );
    picks.extra.as_mut().unwrap().selected.clear();
    assert!(change.picked(&picks, &bindings, &none).is_err());
}

#[test]
fn extras_reject_stale_or_tampered_rows_and_out_of_range_indices() {
    let wheel = collection_and_extras();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let change = collections(&wheel, &bindings);
    let mut extra = change.extras(&bindings, &none);
    extra.selected.insert(0);
    let picks = Picks {
        skipped: (0..change.rows.len()).collect(),
        extra: Some(extra.clone()),
        ..Picks::default()
    };
    let blocked = ExcludedApplications::new(vec!["chrome".into()]).unwrap();
    assert!(change.picked(&picks, &bindings, &blocked).is_err());
    assert!(change.picked(&picks, &[], &none).is_err());
    for mutation in 0..7 {
        let mut invalid = picks.clone();
        let edited = invalid.extra.as_mut().unwrap();
        match mutation {
            0 => edited.rows[0].label = "其他名称".into(),
            1 => edited.rows.swap(0, 1),
            2 => edited.rows[0].route = Route::EaClip(Verb::NewNote),
            3 => {
                edited.selected.insert(extra.rows.len());
            }
            4 => edited.alternate_page = None,
            5 => edited.rows[extra.alternate_page.unwrap().0].route = Route::ClearDesktopPage,
            _ => {
                invalid.skipped.insert(change.rows.len());
            }
        }
        assert!(change.picked(&invalid, &bindings, &none).is_err());
    }
}

#[test]
fn combined_picks_limit_counts_only_checked_cells() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![legacy("选中收藏", 1), legacy("设置菜单", 2)];
    position_slots(&mut wheel.slots);
    for index in 0..16 {
        wheel
            .copy_layout_to_application(None, &format!("app{index}.exe"))
            .unwrap();
    }
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let change = collections(&wheel, &bindings);
    let mut extra = change.extras(&bindings, &none);
    assert_eq!(extra.rows.len(), 17);
    extra.selected.extend(0..16);
    let mut picks = Picks {
        extra: Some(extra),
        ..Picks::default()
    };
    assert!(change
        .picked(&picks, &bindings, &none)
        .unwrap_err()
        .contains("32"));
    picks.skipped.insert(1);
    assert_eq!(
        change.picked(&picks, &bindings, &none).unwrap().rows.len(),
        32
    );
}
