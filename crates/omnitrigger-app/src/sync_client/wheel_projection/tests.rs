use super::*;
use crate::{execution::CommandAction, wheels::WheelAccent, window_action::WindowOperation};

fn slot(index: u8, action: ActionSpec) -> WheelSlot {
    let (ring, sector, sectors) = match index {
        0..=7 => (0, index, 8),
        8..=23 => (1, index - 8, 16),
        _ => (2, index - 24, 8),
    };
    WheelSlot {
        label: format!("位置 {index}"),
        position: Some(WheelPosition {
            ring,
            sector,
            sectors,
            half_step: ring == 1,
        }),
        action,
        scene: None,
    }
}

fn command() -> ActionSpec {
    ActionSpec::Command(CommandAction {
        program: "private-program.exe".into(),
        args: vec!["private-argument".into()],
        working_directory: Some("private-directory".into()),
    })
}

fn chromium() -> Wheels {
    let mut wheels = Wheels::default();
    let wheel = &mut wheels.wheels[0];
    wheel.accent = WheelAccent::Violet;
    let mut slots: Vec<_> = (0..28)
        .map(|index| {
            let action = match index {
                0..=11 => ActionSpec::SendShortcut(ShortcutAction::new(vec![162, 160, 84])),
                12..=15 => ActionSpec::Browser(BrowserAction {
                    command: BrowserCommand::ReloadTab,
                    profile: None,
                }),
                16..=20 => ActionSpec::Window(WindowAction {
                    operation: WindowOperation::ToggleMaximize,
                }),
                21..=24 => ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu)),
                25 => ActionSpec::EditWheel {},
                _ => command(),
            };
            let mut item = slot(index, action);
            if index >= 26 {
                item.label = "private-name".into();
            }
            item
        })
        .collect();
    slots.reverse();
    wheel.app_overrides.push(WheelApplicationOverride {
        process: "Chrome.exe".into(),
        slots,
    });
    wheels
}

#[test]
fn chrome_positions_travel_without_private_actions_or_implicit_reordering() {
    let source = chromium();
    let mut projected = extract(&source).unwrap();
    assert!(!serde_json::to_string(&projected)
        .unwrap()
        .contains("private"));
    assert_eq!(
        portable_slots(&source),
        [vec![true; 4], vec![false; 2], vec![true; 26]].concat()
    );
    assert_eq!(restore(&source, &projected).unwrap(), source);
    let empty = Wheels { wheels: Vec::new() };
    let installed = restore(&empty, &projected).unwrap();
    let chrome = &installed.wheels[0].app_overrides[0];
    assert_eq!(chrome.process, "Chrome.exe");
    assert_eq!(chrome.slots.len(), 26);
    assert_eq!(
        chrome.slots[8].position,
        Some(WheelPosition {
            ring: 1,
            sector: 0,
            sectors: 16,
            half_step: true
        })
    );
    assert_eq!(extract(&installed).unwrap(), projected);

    let wheel = projected.wheels.get_mut("orbit-edit").unwrap();
    let mut incoming = wheel.apps.remove("Chrome.exe").unwrap();
    incoming[10].label = "新标题".into();
    incoming.reverse();
    wheel.apps.insert("chrome.exe".into(), incoming);
    let applied = restore(&source, &projected).unwrap();
    let mut expected = source;
    let app = &mut expected.wheels[0].app_overrides[0];
    app.process = "chrome.exe".into();
    app.slots[17].label = "新标题".into();
    assert_eq!(applied, expected);
}

#[test]
fn mixed_app_rejects_private_overlap_geometry_change_and_whole_deletion() {
    let source = chromium();
    let edit = |change: fn(&mut Vec<Slot>)| {
        let mut data = extract(&source).unwrap();
        let wheel = data.wheels.get_mut("orbit-edit").unwrap();
        change(wheel.apps.get_mut("Chrome.exe").unwrap());
        data.validate().unwrap();
        restore(&source, &data).unwrap_err()
    };
    assert!(edit(|app| app[25].position.as_mut().unwrap().sector = 2).contains("已有本机"));
    assert!(edit(|app| {
        for slot in &mut app[24..] {
            slot.position.as_mut().unwrap().half_step = true;
        }
    })
    .contains("偏移"));
    assert!(edit(|app| {
        app.truncate(2);
        for slot in app {
            slot.position = None;
        }
    })
    .contains("无方位"));
    let mut data = extract(&source).unwrap();
    data.wheels.get_mut("orbit-edit").unwrap().apps.clear();
    assert!(restore(&source, &data).is_err());
    assert!(restore(&source, &Data::default()).is_err());
    let portable = restore(&Wheels::default(), &extract(&source).unwrap()).unwrap();
    assert_eq!(
        restore(&portable, &data).unwrap().wheels[0]
            .app_overrides
            .len(),
        0
    );
    assert!(restore(&portable, &Data::default())
        .unwrap()
        .wheels
        .is_empty());
}

#[test]
fn implicit_private_layout_and_scene_layers_never_leak_and_survive_refresh() {
    let mut source = Wheels::default();
    let wheel = &mut source.wheels[0];
    let mut layer = slot(0, ActionSpec::ShowSearch);
    layer.scene = Some("private-scene".into());
    layer.label = "private-layer".into();
    let mut legacy = wheel.slots.clone();
    legacy[1].action = command();
    wheel.app_overrides.push(WheelApplicationOverride {
        process: "private-app.exe".into(),
        slots: legacy.clone(),
    });
    wheel.slots = vec![layer.clone(), slot(0, ActionSpec::Notification)];
    let mut local = chromium().wheels.remove(0);
    local.id = "private-wheel".into();
    local.slots = legacy;
    source.wheels.push(local);
    let mut public = extract(&source).unwrap();
    assert_eq!(public.wheels.len(), 1);
    assert!(!serde_json::to_string(&public).unwrap().contains("private"));
    let mask = portable_slots(&source);
    assert_eq!(mask.len(), 2 + 4 + 4 + 28);
    assert!(mask[1]);
    assert_eq!(mask.iter().filter(|&&include| include).count(), 1);
    assert_eq!(restore(&source, &public).unwrap(), source);
    let first = public.wheels.get_mut("orbit-edit").unwrap();
    first.slots[0].label = "新动作".into();
    let result = restore(&source, &public).unwrap();
    assert_eq!(result.wheels[0].slots[0], layer);
    assert_eq!(result.wheels[0].slots[1].label, "新动作");
    let first = public.wheels.get_mut("orbit-edit").unwrap();
    first
        .apps
        .insert("PRIVATE-APP.exe".into(), first.slots.clone());
    assert!(restore(&source, &public).is_err());
}

#[test]
fn only_exact_actions_are_portable() {
    let mut custom = PluginActionRef::eaclip(Verb::ClipShow);
    custom.parameters.insert("key".into(), json!("private"));
    let mut timed = ShortcutAction::new(vec![162, 67]);
    timed.timing.key_down_delay_ms = 42;
    for action in [
        ActionSpec::Plugin(custom),
        ActionSpec::Plugin(PluginActionRef::inspector()),
        ActionSpec::SendShortcut(timed),
        ActionSpec::Browser(BrowserAction {
            command: BrowserCommand::NewTab {
                url: Some("https://example.invalid".into()),
            },
            profile: None,
        }),
        ActionSpec::Browser(BrowserAction {
            command: BrowserCommand::GoForward,
            profile: Some("profile".into()),
        }),
        ActionSpec::Browser(BrowserAction {
            command: BrowserCommand::Call {
                method: "tabs.query".into(),
                args: Vec::new(),
            },
            profile: None,
        }),
    ] {
        assert!(!portable_slot(&slot(0, action)));
    }
    for action in HISTORY_VERBS
        .into_iter()
        .chain(WHEEL_VERBS)
        .map(|verb| ActionSpec::Plugin(PluginActionRef::eaclip(verb)))
        .chain([ActionSpec::Browser(BrowserAction {
            command: BrowserCommand::NewTab { url: None },
            profile: None,
        })])
    {
        let mut original = Wheels::default();
        original.wheels[0].slots = vec![slot(0, action)];
        let projected = extract(&original).unwrap();
        assert_eq!(restore(&Wheels::default(), &projected).unwrap(), original);
    }
}
