use super::*;
use crate::wheels::WheelPosition;

fn cell(layout: usize, slot: usize) -> Cell {
    Cell { layout, slot }
}

fn slot(index: usize) -> WheelSlot {
    WheelSlot {
        label: "同名".into(),
        action: ActionSpec::Notification,
        position: Some(WheelPosition {
            ring: (index / 16) as u8,
            sector: (index % 16) as u8,
            sectors: 16,
            half_step: true,
        }),
        scene: None,
    }
}

fn wheel_with_scenes() -> WheelDefinition {
    let mut wheel = Wheels::default().wheels.remove(0);
    // 同一方位的场景格排在通用格之前，过滤后的下标不能用于定位。
    wheel.slots = vec![slot(9), slot(1), slot(9)];
    wheel.slots[0].scene = Some("work".into());
    wheel.slots[1].action = super::super::tests::external("demo", Some("已停用"));
    wheel
        .copy_layout_to_application(None, "Chrome.exe")
        .unwrap();
    wheel.app_overrides[0].slots[1].action =
        ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
    wheel.validate().unwrap();
    wheel
}

#[test]
fn scopes_preserve_original_indices_and_count_each_slot_once_across_kinds() {
    let wheel = wheel_with_scenes();
    let mut list = Inventory::new(&wheel, ReplacementScope::Current(None));
    assert_eq!(list.visible(), [cell(0, 1), cell(0, 2)]);
    assert_eq!(list.cells(Kind::External), [cell(0, 1)]);
    list.set_scope(ReplacementScope::Current(Some(WheelScope::Scene(
        "work".into(),
    ))));
    assert_eq!(list.visible(), [cell(0, 0)]);
    list.set_scope(ReplacementScope::Current(Some(WheelScope::App(
        "Chrome.exe".into(),
    ))));
    assert_eq!(list.visible(), [cell(1, 0), cell(1, 1), cell(1, 2)]);
    assert!(list.cells(Kind::External).is_empty());
    list.set_scope(ReplacementScope::Current(Some(WheelScope::AppScene {
        process: "Chrome.exe".into(),
        name: "work".into(),
    })));
    assert_eq!(list.visible(), [cell(1, 0)]);
    assert!(list.cells(Kind::EaClip).is_empty());
    list.set_scope(ReplacementScope::All);
    assert_eq!(list.cells(Kind::EaClip), [cell(1, 1)]);
    assert_eq!(list.cells(Kind::Connector), [cell(1, 1)]);
    assert_eq!(
        list.visible(),
        [
            cell(0, 0),
            cell(0, 1),
            cell(0, 2),
            cell(1, 0),
            cell(1, 1),
            cell(1, 2)
        ]
    );
}

#[test]
fn location_distinguishes_same_named_cells_across_scenes_and_rejects_stale_targets() {
    let wheel = wheel_with_scenes();
    let list = Inventory::new(&wheel, ReplacementScope::All);
    let scenes = CompiledScenes::default();
    let locate = |cell| list.locate(&wheel, &list.scope, cell, &scenes);
    assert_eq!(
        locate(cell(0, 0)),
        Some((Some(WheelScope::Scene("work".into())), (0, 9)))
    );
    assert_eq!(locate(cell(0, 2)), Some((None, (0, 9))));
    assert_eq!(
        locate(cell(1, 0)),
        Some((
            Some(WheelScope::AppScene {
                process: "Chrome.exe".into(),
                name: "work".into()
            }),
            (0, 9)
        ))
    );
    assert_eq!(
        locate(cell(1, 2)),
        Some((Some(WheelScope::App("Chrome.exe".into())), (0, 9)))
    );

    let mut changed = wheel.clone();
    changed.slots[1].action = ActionSpec::ShowSearch;
    assert!(list
        .locate(&changed, &list.scope, cell(1, 2), &scenes)
        .is_none());
    assert!(list
        .locate(
            &wheel,
            &ReplacementScope::Current(None),
            cell(0, 2),
            &scenes
        )
        .is_none());
}

#[test]
fn builtin_only_pages_reject_stale_clicks_and_reset_on_filter_and_scope_changes() {
    let mut wheel = Wheels::default().wheels.remove(0);
    wheel.slots = (0..=2 * PAGE_SIZE).map(slot).collect();
    wheel.validate().unwrap();
    let mut list = Inventory::new(&wheel, ReplacementScope::All);
    assert!(list.cells(Kind::External).is_empty());
    assert_eq!(list.pages(), 3);
    let first = list.cursor;
    let second = Cursor { page: 1, ..first };
    let builtin = Cursor {
        kind: Kind::Builtin,
        ..first
    };
    assert!(list.navigate(first, second));
    assert!(!list.navigate(first, builtin));
    assert!(!list.navigate(second, Cursor { page: 1, ..builtin }));
    assert!(list.navigate(second, builtin));
    assert_eq!(list.visible()[0], cell(0, 0));
    assert!(list.navigate(builtin, Cursor { page: 1, ..builtin }));
    assert!(list.navigate(list.cursor, Cursor { page: 2, ..builtin }));
    assert_eq!(list.visible(), [cell(0, 2 * PAGE_SIZE)]);
    assert!(!list.navigate(list.cursor, Cursor { page: 3, ..builtin }));
    let scenes = CompiledScenes::default();
    assert!(list
        .locate(&wheel, &list.scope, cell(0, 0), &scenes)
        .is_none());
    assert!(list
        .locate(&wheel, &list.scope, list.visible()[0], &scenes)
        .is_some());

    list.set_scope(ReplacementScope::Current(None));
    assert!(list.cursor == first);
    assert_eq!(list.visible()[0], cell(0, 0));
    list.set_scope(ReplacementScope::Current(Some(WheelScope::Scene(
        "empty".into(),
    ))));
    assert_eq!(list.pages(), 0);
    assert!(list.visible().is_empty());
    assert!(!list.navigate(first, builtin));
    assert!(list
        .locate(&wheel, &list.scope, cell(0, 0), &scenes)
        .is_none());
}
