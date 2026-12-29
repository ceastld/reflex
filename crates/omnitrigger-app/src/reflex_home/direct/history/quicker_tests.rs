use super::*;
use crate::{
    reflex_home::direct::tests::{clipboard, menu, plugin, slot, wheel},
    wheel_workspace::position_slots,
};
use serde_json::json;

fn external_clip() -> ActionSpec {
    let mut clip = menu();
    clip.command.args[0] = clip.command.args[0].replace("12345678", "ababcdef");
    ActionSpec::External(clip)
}

#[test]
fn independent_external_clipboard_replaces_only_chosen_layouts_and_rechecks_the_source() {
    let mut source = wheel(&external_clip());
    source
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    let mut choice = Choice::new(Plan::independent(&source).unwrap(), None);
    assert!(choice.plan.original.is_none());
    assert_eq!(choice.counts(), (2, 2));
    choice.toggle(1);
    let mut actual = source.clone();
    choice.apply(&mut actual, None).unwrap();
    source.slots[0].action = plugin(Verb::ClipToggle);
    source.slots[1].action = plugin(Verb::FileMenu);
    assert_eq!(actual, source);
    assert!(choice.apply(&mut actual, None).is_err());
    let remaining = Choice::new(Plan::independent(&actual).unwrap(), None);
    assert_eq!(remaining.counts(), (1, 1));
    remaining.apply(&mut actual, None).unwrap();
    assert!(Plan::independent(&actual).is_none());
}

#[test]
fn package_and_quicker_history_are_separate_even_when_the_shortcut_is_pending() {
    let old = clipboard(json!({"profile":"product"}));
    let external = external_clip();
    let mut source = wheel(&old);
    source
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    source.app_overrides[0].slots[0].action = external.clone();
    let mut choice = Choice::new(Plan::independent(&source).unwrap(), None);
    assert_eq!(choice.counts(), (0, 0));
    assert!(choice.paired_layouts().is_none());
    assert!(choice.label(1).contains("Quicker 剪贴板"));
    assert!(choice.label(0).contains("旧动作包"));
    choice.rows[1].toggle(Verb::ClipToggle);
    let mut actual = source.clone();
    choice.apply(&mut actual, Some(&old)).unwrap();
    let mut expected = source.clone();
    expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
    assert_eq!(actual, expected);

    assert!(Plan::new(&source, &external).is_none());
    let linked = Plan::new(&source, &old).unwrap();
    assert_eq!(linked.clips, 1);
    linked
        .apply(&mut source, Some(&old), |cell| {
            cell.verb == Verb::ClipToggle
        })
        .unwrap();
    assert_eq!(source.slots[0].action, plugin(Verb::ClipToggle));
    assert_eq!(source.app_overrides[0].slots[0].action, external);
    assert!(Plan::new(&source, &old).is_none());
}

#[test]
fn competing_calls_or_reused_quicker_ids_block_the_clipboard_across_the_wheel() {
    let collision = wheel(&ActionSpec::External(menu()));
    assert!(Plan::independent(&collision).is_none());
    let mut source = wheel(&external_clip());
    position_slots(&mut source.slots);
    let mut other = source.slots[0].clone();
    other.scene = Some("work".into());
    other.position = source.slots[1].position;
    for conflict in 0..4 {
        let mut extra = other.clone();
        let ActionSpec::External(call) = &mut extra.action else {
            panic!()
        };
        match conflict {
            0 => call.command.args[0] = call.command.args[0].replace("ababcdef", "87654321"),
            1 => call.command.program = r"D:\Other\QuickerStarter.exe".into(),
            _ => {
                extra.label = "其他用途".into();
                call.command.args[0] = call.command.args[0].replace("ababcdef", "ABABCDEF");
                if conflict == 3 {
                    call.disabled_reason = Some("已停用".into());
                    call.command.args.push("custom".into());
                }
            }
        }
        let mut current = source.clone();
        current.slots.push(extra);
        let plan = Plan::independent(&current).unwrap();
        assert_eq!((plan.clips, plan.menus), (0, 1));
        assert_eq!(Choice::new(plan, None).counts(), (0, 0));
    }
}

#[test]
fn hidden_or_ambiguous_clipboard_targets_only_block_their_own_layout() {
    let mut source = wheel(&external_clip());
    position_slots(&mut source.slots);
    source
        .copy_layout_to_application(None, "editor.exe")
        .unwrap();
    let mut stale = PluginActionRef::eaclip(Verb::ClipToggle);
    stale.action_version += 1;
    stale.parameters.insert("extra".into(), json!(true));
    for (label, action, shadow) in [
        ("其他名称", ActionSpec::Plugin(stale), false),
        ("剪贴板", clipboard(json!({})), false),
        (" 切换剪贴板历史 ", ActionSpec::Notification, false),
        ("其他名称", ActionSpec::Notification, true),
    ] {
        let mut current = source.clone();
        let mut extra = slot(label, action);
        extra.scene = Some("work".into());
        extra.position = current.slots[usize::from(!shadow)].position;
        current.slots.push(extra);
        let mut expected = current.clone();
        let choice = Choice::new(Plan::independent(&current).unwrap(), None);
        assert_eq!(choice.counts(), (1, 1));
        choice
            .apply(&mut current, choice.plan.original.as_ref())
            .unwrap();
        expected.app_overrides[0].slots[0].action = plugin(Verb::ClipToggle);
        expected.app_overrides[0].slots[1].action = plugin(Verb::FileMenu);
        assert_eq!(current, expected);
    }
}
