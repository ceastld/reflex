use super::*;
use ConflictChoice::{Local, Remote};

fn slot(ring: u8, sector: u8, label: &str) -> Slot {
    Slot {
        label: label.into(),
        position: Some(Position {
            ring,
            sector,
            sectors: if ring == 1 { 16 } else { 8 },
            half_step: ring == 1,
        }),
        action: Action::Shortcut(vec![162, 67]),
    }
}

fn fixture() -> Data {
    let wheel = Wheel {
        name: "常用".into(),
        accent: "mint".into(),
        slots: vec![slot(0, 0, "复制"), slot(0, 2, "粘贴")],
        apps: BTreeMap::from([(
            "chrome.exe".to_owned(),
            vec![slot(2, 7, "新建"), slot(1, 12, "刷新"), slot(1, 8, "后退")],
        )]),
    };
    Data {
        wheels: BTreeMap::from([("orbit".into(), wheel)]),
    }
}

fn wheel(d: &mut Data) -> &mut Wheel {
    d.wheels.get_mut("orbit").unwrap()
}

fn chrome(d: &mut Data) -> &mut Vec<Slot> {
    wheel(d).apps.get_mut("chrome.exe").unwrap()
}

#[test]
fn strict_wheel_names_geometry_shortcuts_and_action_allowlist() {
    let original = fixture();
    assert_eq!(original.validate(), Ok(()));
    assert_eq!(Data::default().validate(), Ok(()));
    for action in [
        Action::Window("toggle_topmost".into()),
        Action::Browser("new_tab".into()),
        Action::EaClip("file-menu".into()),
        Action::EaClip("save-page-link".into()),
        Action::Shortcut(vec![162, 160, 84]),
        Action::Shortcut(vec![8]),
        Action::Notification,
        Action::EditWheel,
        Action::ShowSearch,
    ] {
        let mut data = original.clone();
        chrome(&mut data)[0].action = action;
        assert!(data.validate().is_ok());
    }
    for action in [
        Action::Window("run".into()),
        Action::Browser("call".into()),
        Action::Browser("new_tab https://invalid".into()),
        Action::EaClip("file-menu --arg".into()),
        Action::Shortcut(vec![]),
        Action::Shortcut(vec![162, 163, 84]),
        Action::Shortcut(vec![84, 160]),
        Action::Shortcut(vec![0x11, 84]),
        Action::Shortcut(vec![0x01]),
    ] {
        let mut data = original.clone();
        chrome(&mut data)[0].action = action;
        assert!(data.validate().is_err());
    }
    let invalid: &[fn(&mut Wheel)] = &[
        |w| w.name = "  ".into(),
        |w| w.accent = "unknown".into(),
        |w| w.slots.clear(),
        |w| w.slots[0].label = "换\n行".into(),
        |w| w.slots[0].position = None,
        |w| w.slots[0].position.as_mut().unwrap().ring = 3,
        |w| w.slots[0].position.as_mut().unwrap().half_step = true,
        |w| w.slots[0].position.as_mut().unwrap().sectors = 9,
        |w| w.slots.push(slot(0, 2, "重复")),
        |w| w.slots.push(slot(2, 8, "越界")),
        |w| {
            w.apps.insert("CHROME.EXE".into(), w.slots.clone());
        },
        |w| {
            w.apps.insert("dir/app.exe".into(), w.slots.clone());
        },
    ];
    for change in invalid {
        let mut data = original.clone();
        change(wheel(&mut data));
        assert!(data.validate().is_err());
    }
}

#[test]
fn independent_edits_merge_for_each_sector_in_remote_order() {
    let base = fixture();
    let mut a = base.clone();
    let mut b = base.clone();
    chrome(&mut a).reverse();
    assert!(equivalent(&a, &base));
    assert_eq!(reconcile(&base, &a, &b, None).data, b);
    chrome(&mut a)[0].label = "前进".into();
    chrome(&mut a).push(slot(0, 1, "选项"));
    wheel(&mut a).name = "浏览器".into();
    chrome(&mut b)[1].label = "重新载入".into();
    chrome(&mut b).push(slot(1, 1, "恢复"));
    wheel(&mut b).accent = "violet".into();
    let review = reconcile(&base, &a, &b, None);
    assert!(review.conflicts.is_empty());
    assert_eq!(review.data.validate(), Ok(()));
    let merged = &review.data.wheels["orbit"];
    assert_eq!(merged.name, "浏览器");
    assert_eq!(merged.accent, "violet");
    assert_eq!(
        merged.apps["chrome.exe"],
        [
            slot(2, 7, "新建"),
            slot(1, 12, "重新载入"),
            slot(1, 8, "前进"),
            slot(1, 1, "恢复"),
            slot(0, 1, "选项"),
        ]
    );
    assert!(equivalent(
        &review.data,
        &reconcile(&base, &b, &a, None).data
    ));
    assert_eq!(reconcile(&base, &a, &review.data, None).data, review.data);
}

#[test]
fn same_position_requires_choice_but_other_edits_survive() {
    let base = fixture();
    let mut a = base.clone();
    let mut b = base.clone();
    chrome(&mut a)[1].label = "粘贴".into();
    chrome(&mut a)[1].action = Action::Shortcut(vec![162, 86]);
    chrome(&mut b)[1].label = "窗口".into();
    chrome(&mut b)[1].action = Action::Window("restore".into());
    chrome(&mut a)[0].label = "独立".into();
    chrome(&mut b)[2].label = "另一处".into();
    let review = reconcile(&base, &a, &b, None);
    assert_eq!(review.conflicts.len(), 1);
    for label in ["chrome.exe", "第 2 圈", "第 13 格", "粘贴", "窗口"] {
        assert!(review.conflicts[0].contains(label));
    }
    for (side, source) in [(Local, &a), (Remote, &b)] {
        let result = reconcile(&base, &a, &b, Some(side)).data;
        let slots = &result.wheels["orbit"].apps["chrome.exe"];
        assert_eq!(slots[1], source.wheels["orbit"].apps["chrome.exe"][1]);
        assert_eq!(slots[0].label, "独立");
        assert_eq!(slots[2].label, "另一处");
    }
}

#[test]
fn deletion_against_edit_is_explicit_at_each_level() {
    let base = fixture();
    let mut edited = base.clone();
    chrome(&mut edited)[1].label = "已调整".into();
    let mut deleted = base.clone();
    chrome(&mut deleted).remove(1);
    let mut no_chrome = base.clone();
    wheel(&mut no_chrome).apps.clear();
    for removed in [deleted, no_chrome, Data::default()] {
        assert_eq!(reconcile(&base, &removed, &base, None).data, removed);
        assert_eq!(reconcile(&base, &removed, &edited, None).conflicts.len(), 1);
        assert_eq!(
            reconcile(&base, &removed, &edited, Some(Local)).data,
            removed
        );
        assert_eq!(
            reconcile(&base, &removed, &edited, Some(Remote)).data,
            edited
        );
    }
}

#[test]
fn clearing_a_ring_preserves_a_concurrent_new_sector() {
    let base = fixture();
    let mut cleared = base.clone();
    let mut edited = base.clone();
    chrome(&mut cleared).truncate(1);
    chrome(&mut edited)[1].label = "用户调整".into();
    chrome(&mut edited).push(slot(1, 5, "新格"));
    let merged = reconcile(&base, &cleared, &edited, Some(Local));
    assert_eq!(merged.conflicts.len(), 1);
    assert!(merged.conflicts[0].contains("用户调整"));
    assert!(merged.conflicts[0].contains("已删除"));
    assert_eq!(
        merged.data.wheels["orbit"].apps["chrome.exe"],
        [slot(2, 7, "新建"), slot(1, 5, "新格")]
    );
}

#[test]
fn geometry_conflict_keeps_other_rings_and_an_empty_merge_is_rejected() {
    let base = fixture();
    let mut a = base.clone();
    let mut b = base.clone();
    for s in &mut chrome(&mut a)[1..] {
        s.position.as_mut().unwrap().half_step = false;
    }
    chrome(&mut b)[0].label = "保留".into();
    chrome(&mut b)[1].label = "同圈".into();
    let result = reconcile(&base, &a, &b, Some(Local));
    assert_eq!(result.conflicts.len(), 1);
    assert_eq!(result.data.validate(), Ok(()));
    assert_eq!(
        result.data.wheels["orbit"].apps["chrome.exe"][0].label,
        "保留"
    );
    let mut a = base.clone();
    let mut b = base.clone();
    wheel(&mut a).slots.remove(0);
    wheel(&mut b).slots.remove(1);
    let result = reconcile(&base, &a, &b, Some(Remote));
    assert_eq!(result.conflicts.len(), 1);
    assert_eq!(result.data, b);
}

#[test]
fn old_layout_preserves_sequence_and_process_spelling() {
    let mut base = fixture();
    for s in &mut wheel(&mut base).slots {
        s.position = None;
    }
    let mut a = base.clone();
    let mut b = base.clone();
    wheel(&mut a).slots.reverse();
    assert!(!equivalent(&base, &a));
    wheel(&mut a).slots.reverse();
    wheel(&mut a).slots[0].label = "一".into();
    wheel(&mut b).slots[1].label = "二".into();
    let old = wheel(&mut a).apps.remove("chrome.exe").unwrap();
    wheel(&mut a).apps.insert("Chrome.EXE".into(), old);
    chrome(&mut b)[1].label = "另一端".into();
    let merged = reconcile(&base, &a, &b, None);
    assert!(merged.conflicts.is_empty());
    let w = &merged.data.wheels["orbit"];
    assert_eq!(w.slots[0].label, "一");
    assert_eq!(w.slots[1].label, "二");
    assert_eq!(w.apps.len(), 1);
    assert_eq!(w.apps["Chrome.EXE"][1].label, "另一端");
    wheel(&mut a).slots.pop();
    assert!(!reconcile(&base, &a, &b, None).conflicts.is_empty());
}
