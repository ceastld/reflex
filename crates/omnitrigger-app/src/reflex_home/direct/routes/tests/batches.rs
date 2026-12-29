use super::*;

#[test]
fn a_chrome_trigger_never_preselects_an_unreachable_application_or_duplicate_plugin() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        legacy("搜索选中", 1),
        legacy("打开网页", 2),
        legacy("书签菜单", 3),
        legacy("文件菜单", 4),
        legacy("剪贴板", 5),
        slot("我的文件", ActionSpec::Notification),
        slot("我的书签", ActionSpec::Notification),
    ];
    position_slots(&mut wheel.slots);
    for app in ["Chrome.EXE", "Code.exe"] {
        wheel.copy_layout_to_application(None, app).unwrap();
    }
    let mut bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let all = local_batches(&wheel, &bindings, &none);
    assert_eq!(all[0].0.rows.len(), 15);
    bindings[0].spec.process_scope.allow = vec!["chrome.exe".into()];
    let scoped = local_batches(&wheel, &bindings, &none);
    assert_eq!(scoped[0].0.rows.len(), 10);
    assert!(scoped[0]
        .0
        .rows
        .iter()
        .all(|r| r.process.as_deref() != Some("Code.exe")));
    let slots = &mut wheel.app_overrides[0].slots;
    slots[5].action = plugin(Verb::FileMenu);
    slots[6].action = plugin(Verb::Bookmarks);
    let unique = local_batches(&wheel, &bindings, &none);
    assert_eq!(unique[0].0.rows.len(), 8);
    assert!(unique[0].0.rows.iter().all(|r| r.process.is_none()
        || !matches!(r.route, Route::EaClip(Verb::FileMenu | Verb::Bookmarks))));
}

#[test]
fn local_batches_cover_the_same_22_cells_and_leave_19_after_chrome() {
    let mut wheel = collection_and_extras();
    let (first, rest) = wheel.app_overrides.split_at_mut(1);
    std::mem::swap(&mut first[0].slots[5], &mut rest[2].slots[5]);
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let batches = local_batches(&wheel, &bindings, &none);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches, local_batches(&wheel, &bindings, &none));
    let (change, quick) = &batches[0];
    assert!(quick.skipped.is_empty() && quick.extra.is_none());
    assert_eq!(quick.alternatives.len(), 6);
    let full = change.picked(quick, &bindings, &none).unwrap();
    assert_eq!(full.counts(), (22, 0, 0));
    let desktop = &full.after.app_overrides[1].slots;
    assert_eq!(desktop[0].action, plugin(Verb::SaveSelectedFiles));
    assert_eq!(desktop[1].action, plugin(Verb::SaveTypedLink));
    assert_eq!(desktop[5].action, plugin(Verb::OpenFavorites));
    assert_eq!(desktop[6], wheel.app_overrides[1].slots[6]);
    let chrome = change.quick_layout(quick, Some("Chrome.EXE")).unwrap();
    let saved = change.picked(&chrome, &bindings, &none).unwrap();
    assert_eq!(saved.counts(), (3, 0, 0));
    assert_eq!(
        saved.after.app_overrides[0].slots[0].action,
        plugin(Verb::CollectSelection)
    );
    let remaining = remaining_batch(change, quick, &saved.after, &bindings, &none).unwrap();
    assert_eq!(local_batches(&saved.after, &bindings, &none), [remaining]);
    let (rest, picks) = local_batches(&saved.after, &bindings, &none).pop().unwrap();
    assert_eq!(rest.counts(), (19, 0, 0));
    assert_eq!(
        rest.picked(&picks, &bindings, &none).unwrap().after,
        full.after
    );
    assert!(local_batches(&full.after, &bindings, &none).is_empty());
}

#[test]
fn local_batches_skip_old_packages_additions_and_unavailable_copy_alternatives() {
    let mut wheel = source();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let batches = local_batches(&wheel, &bindings, &none);
    assert_eq!(batches[0].0.rows.len(), 1);
    assert_eq!(batches[0].0.rows[0].route, Route::EaClip(Verb::FileMenu));
    wheel.slots = vec![
        legacy("选中收藏", 1),
        slot("自定义", plugin(Verb::CollectSelection)),
    ];
    position_slots(&mut wheel.slots);
    wheel
        .copy_layout_to_application(None, "Chrome.EXE")
        .unwrap();
    assert!(!list(&wheel, &bindings, &none).is_empty());
    assert!(local_batches(&wheel, &bindings, &none).is_empty());
    wheel.slots[1].action = ActionSpec::Notification;
    let mut shadow = wheel.slots[0].clone();
    shadow.scene = Some("work".into());
    shadow.label = "同位".into();
    wheel.slots.push(shadow);
    assert!(local_batches(&wheel, &bindings, &none).is_empty());
}

#[test]
fn local_batches_keep_layouts_together_without_losing_any_rows() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = vec![
        legacy("设置菜单", 1),
        legacy("云笔记", 2),
        legacy("选中收藏", 3),
    ];
    position_slots(&mut wheel.slots);
    for i in 0..12 {
        wheel
            .copy_layout_to_application(None, &format!("app{i}.exe"))
            .unwrap();
    }
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let batches = local_batches(&wheel, &bindings, &none);
    assert_eq!(
        batches
            .iter()
            .map(|(change, _)| change.rows.len())
            .collect::<Vec<_>>(),
        [30, 9]
    );
    let mut layouts = HashSet::new();
    for (change, picks) in &batches {
        let saved = change.picked(picks, &bindings, &none).unwrap();
        let processes = saved
            .rows
            .iter()
            .map(|r| &r.process)
            .collect::<HashSet<_>>();
        assert_eq!(processes.len() * 3, saved.rows.len());
        assert!(processes.into_iter().all(|p| layouts.insert(p.clone())));
    }
    assert_eq!(layouts.len(), 13);
}

#[test]
fn remaining_batch_keeps_only_the_same_original_call_and_chosen_purpose() {
    let wheel = application_routes();
    let bindings = trigger(&wheel);
    let none = ExcludedApplications::default();
    let batches = local_batches(&wheel, &bindings, &none);
    let rows = &batches[0].0.rows;
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter()
            .filter(|r| r.route == Route::EaClip(Verb::Reopen))
            .count(),
        2
    );
    let entries = list(&wheel, &bindings, &none);
    let entry = |action: &str| {
        entries
            .iter()
            .find(|x| x["wheel_route"]["action"] == action)
            .unwrap()
            .clone()
    };
    let previous = plan(
        &wheel,
        &bindings,
        &none,
        &[entry("reopen-list"), entry("chrome-copy-url")],
    )
    .unwrap();
    let quick = previous
        .quick_picks(previous.extras(&bindings, &none))
        .unwrap();
    let chrome = previous.quick_layout(&quick, Some("Chrome.EXE")).unwrap();
    let mut saved = previous.picked(&chrome, &bindings, &none).unwrap().after;
    let remaining = |wheel: &WheelDefinition, excluded: &ExcludedApplications| {
        remaining_batch(&previous, &quick, wheel, &bindings, excluded)
    };
    let (rest, picks) = remaining(&saved, &none).unwrap();
    assert_eq!(rest.rows.len(), 1);
    assert_eq!(rest.rows[0].route, Route::EaClip(Verb::ReopenList));
    assert_eq!(
        rest.picked(&picks, &bindings, &none).unwrap().after,
        previous.after
    );
    let blocked = ExcludedApplications::new(vec!["explorer".into()]).unwrap();
    assert!(remaining(&saved, &blocked).is_none());
    for slot in &mut saved.app_overrides[DESKTOP].slots[4..=5] {
        slot.action = legacy("重开", 99).action;
    }
    assert!(remaining(&saved, &none).is_none());
}
