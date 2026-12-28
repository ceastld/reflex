//! 普通轮盘在选定「重开」时取一次左 Ctrl，后台等待宿主期间不再查询。
//! 快拖仍按原有额外按键取消规则处理，可单独放置「重开列表」。
use super::{ActionSpec, WheelSlot};
use crate::{eaclip::Verb, plugins::PluginActionRef};

fn normal(entry: &WheelSlot) -> bool {
    matches!(&entry.action, ActionSpec::Plugin(r) if Verb::from_reference(r)==Some(Verb::Reopen))
}

pub(crate) fn list_requested(entry: &WheelSlot, left_ctrl: impl FnOnce() -> bool) -> bool {
    normal(entry) && left_ctrl()
}

pub(super) fn clicked(mut entry: WheelSlot, list: bool) -> Result<WheelSlot, &'static str> {
    if list {
        if !normal(&entry) {
            return Err("重开动作已变化，请重新呼出。");
        }
        entry.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ReopenList));
        entry.label = Verb::ReopenList.wheel_label().into();
    }
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn slot(verb: Verb) -> WheelSlot {
        WheelSlot {
            label: "重开".into(),
            scene: None,
            position: None,
            action: ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
        }
    }
    #[test]
    fn click_captures_left_ctrl_once_without_changing_the_definition() {
        let original = slot(Verb::Reopen);
        let flag = list_requested(&original, || true);
        let list = clicked(original.clone(), flag).unwrap();
        assert_eq!(list.action, slot(Verb::ReopenList).action);
        assert_eq!(list.label, "重开列表");
        assert_eq!(original, slot(Verb::Reopen));
        assert_eq!(
            clicked(original.clone(), list_requested(&original, || false)).unwrap(),
            original
        );
    }
    #[test]
    fn unrelated_or_stale_slots_cannot_trigger_the_list() {
        let mut custom = slot(Verb::Reopen);
        let ActionSpec::Plugin(r) = &mut custom.action else {
            unreachable!()
        };
        r.action_version += 1;
        for entry in [custom, slot(Verb::ReopenList), slot(Verb::ClipToggle)] {
            assert!(!list_requested(&entry, || panic!()));
            assert!(clicked(entry.clone(), true).is_err());
            assert_eq!(clicked(entry.clone(), false).unwrap(), entry);
        }
    }
}
