use super::*;
use crate::{reflex_home::direct::routes::tests::collection_and_extras, wheels::WheelActionRef};

const CHROME: Option<Option<&str>> = Some(Some("Chrome.EXE"));
const TEXT: Route = Route::EaClip(Verb::CollectSelection);
const NOTES: Route = Route::EaClip(Verb::OpenFavorites);

fn fixture() -> (Change, Picks, [settings::Binding; 1]) {
    let wheel = collection_and_extras();
    let mut binding = settings::defaults().remove(0);
    binding.enabled = true;
    binding.spec.process_scope = Default::default();
    binding.action = ActionSpec::ShowWheel(WheelActionRef {
        wheel_id: wheel.id.clone(),
    });
    let bindings = [binding];
    let none = ExcludedApplications::default();
    // 同组的 Chrome 设置格来自原方案，其他五格来自补选。
    let entries: Vec<_> = list(&wheel, &bindings, &none)
        .into_iter()
        .filter(|item| {
            let row = &item["wheel_route"];
            matches!(
                row["action"].as_str(),
                Some("collect-copy" | "save-page-link" | "save-selected-link")
            ) || (row["action"] == "edit-wheel" && row["process"] == "Chrome.EXE")
        })
        .collect();
    let change = plan(&wheel, &bindings, &none, &entries).unwrap();
    let all = change.quick_picks(change.extras(&bindings, &none)).unwrap();
    (change, all, bindings)
}

#[test]
fn quick_filter_saves_twelve_then_continues_only_the_ten_deferred_cells() {
    let (change, all, bindings) = fixture();
    let none = ExcludedApplications::default();
    let mut filter = QuickFilter::default();
    assert_eq!(all.all_selected(&change.rows).len(), 22);
    assert!(filter.toggle(&change, &all, "设置菜单", Route::EditWheel));
    assert!(filter.toggle(&change, &all, "云笔记", NOTES));
    assert_eq!(filter.scoped(&change, &all).unwrap(), all);
    let selected = filter.picked(&change, &all).unwrap();
    assert_eq!(selected.alternatives, all.alternatives);
    let saved = change.picked(&selected, &bindings, &none).unwrap();
    assert_eq!(saved.counts(), (12, 0, 0));
    assert!(!saved
        .rows
        .iter()
        .any(|row| row.route == Route::EaClip(Verb::CollectCopy)));

    let (rest, picks) = remaining_batch(&change, &all, &saved.after, &bindings, &none).unwrap();
    assert_eq!(rest.counts(), (10, 0, 0));
    assert!(rest
        .rows
        .iter()
        .all(|r| r.route == Route::EditWheel || r.route == NOTES));
    assert_eq!(
        rest.picked(&picks, &bindings, &none).unwrap().after,
        change.picked(&all, &bindings, &none).unwrap().after
    );
}

#[test]
fn quick_filter_preserves_layout_decisions_and_restores_a_partial_group() {
    let (change, all, _) = fixture();
    let mut filter = QuickFilter::default();
    let count = |f: &QuickFilter| {
        f.picked(&change, &all)
            .unwrap()
            .all_selected(&change.rows)
            .len()
    };
    assert!(filter.select(&change, &all, CHROME));
    assert_eq!(filter.layout(), CHROME);
    assert!(filter.toggle(&change, &all, "设置菜单", Route::EditWheel));
    assert_eq!(count(&filter), 3);
    assert!(filter.select(&change, &all, Some(None)));
    assert_eq!(count(&filter), 4);
    assert!(filter.toggle(&change, &all, "选中收藏", TEXT));
    assert!(filter.select(&change, &all, CHROME));
    assert_eq!(count(&filter), 3);
    assert!(filter.select(&change, &all, None));
    assert_eq!(count(&filter), 20);
    assert!(filter.toggle(&change, &all, "设置菜单", Route::EditWheel));
    assert_eq!(count(&filter), 21);
    assert!(filter.toggle(&change, &all, "选中收藏", TEXT));
    assert_eq!(filter.picked(&change, &all).unwrap(), all);
    assert!(filter.toggle(&change, &all, "选中收藏", TEXT));
    assert_eq!(count(&filter), 17); // 桌面同名格是收藏文件，仍然勾选。
}

#[test]
fn quick_filter_keeps_empty_scope_visible_and_rejects_unavailable_groups() {
    let (change, mut all, bindings) = fixture();
    let text = change
        .rows
        .iter()
        .position(|r| r.label == "选中收藏" && r.process.is_none())
        .unwrap();
    all.skipped.insert(text);
    let mut filter = QuickFilter::default();
    assert!(filter.select(&change, &all, Some(None)));
    for (label, route) in [
        ("设置菜单", Route::EditWheel),
        ("云笔记", NOTES),
        ("网页收藏", Route::EaClip(Verb::SaveSelectedLink)),
    ] {
        assert!(filter.toggle(&change, &all, label, route));
    }
    let empty = filter.picked(&change, &all).unwrap();
    assert!(empty.all_selected(&change.rows).is_empty());
    assert!(change
        .picked(&empty, &bindings, &ExcludedApplications::default())
        .is_err());
    assert_eq!(
        filter
            .scoped(&change, &all)
            .unwrap()
            .all_selected(&change.rows)
            .len(),
        3
    );
    let before = filter.clone();
    assert!(!filter.select(&change, &all, Some(Some("chrome.exe"))));
    for (label, route) in [
        ("选中收藏", TEXT),
        ("选中收藏", Route::EaClip(Verb::CollectCopy)),
        ("网页收藏", Route::EaClip(Verb::SavePageLink)),
        ("编辑轮盘", Route::EditWheel),
        ("贴边隐藏", Route::ClearDisabledHide),
    ] {
        assert!(!filter.toggle(&change, &all, label, route));
    }
    assert_eq!(filter, before);
    assert!(filter.toggle(&change, &all, "云笔记", NOTES));
    let restored = filter.picked(&change, &all).unwrap();
    assert_eq!(restored.all_selected(&change.rows).len(), 1);
    assert!(restored.skipped.contains(&text));
    assert_eq!(restored.alternatives, all.alternatives);
}
