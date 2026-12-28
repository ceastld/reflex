use super::super::{direct, legacy_id};
use crate::{eaclip::Verb, wheels::WheelSlot, ActionSpec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteTarget {
    Clear,
    New,
    Search,
    Open,
}

impl NoteTarget {
    pub(super) const ALL: [Self; 4] = [Self::Clear, Self::New, Self::Search, Self::Open];

    pub(super) fn verb(self) -> Option<Verb> {
        match self {
            Self::Clear => None,
            Self::New => Some(Verb::NewNote),
            Self::Search => Some(Verb::SearchFavorites),
            Self::Open => Some(Verb::OpenFavorites),
        }
    }

    pub(super) fn label(self) -> &'static str {
        self.verb().map_or("清空", Verb::wheel_label)
    }

    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Clear => "只清空所选格子，保留原有笔记。",
            Self::New => "在日常 EaClip 新建空白笔记，编辑后手动保存。",
            Self::Search => "打开 EaClip 搜索窗口，初始范围为本机收藏。",
            Self::Open => "打开日常 EaClip 收藏页，并请求聚焦搜索框。",
        }
    }

    pub(super) fn replace(self, slots: &mut [WheelSlot], index: usize) -> Result<(), String> {
        let verb = self.verb().ok_or("清空不需要替换动作。")?;
        let position = slots
            .get(index)
            .filter(|s| s.scene.is_none() && s.label == "云笔记" && legacy_id(&s.action).is_some())
            .and_then(|s| s.position)
            .ok_or("原「云笔记」格已变化，请返回重新核对。")?;
        let label = verb.wheel_label();
        for (other, slot) in slots.iter().enumerate() {
            if other == index {
                continue;
            }
            if slot.label.trim() == "云笔记"
                || slot
                    .position
                    .is_some_and(|p| p.ring == position.ring && p.sector == position.sector)
            {
                return Err("「云笔记」与其他格同名或同方位，请到轮盘页核对。".into());
            }
            if slot.label.trim() == label
                || matches!(&slot.action, ActionSpec::Plugin(reference)
                    if Verb::from_wheel_action(reference) == Some(verb))
            {
                return Err(format!("此布局已有「{label}」或同名格，请选择其他操作。"));
            }
        }
        slots[index].label = label.into();
        slots[index].action = direct(verb);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        plugins::PluginActionRef,
        reflex_home::direct::tests::{menu, slot},
        wheels::WheelPosition,
    };

    fn note() -> WheelSlot {
        WheelSlot {
            position: Some(WheelPosition {
                ring: 1,
                sector: 3,
                sectors: 8,
                half_step: true,
            }),
            ..slot("云笔记", ActionSpec::External(menu()))
        }
    }

    #[test]
    fn each_note_choice_changes_only_the_label_and_action() {
        assert_eq!(
            NoteTarget::ALL.map(NoteTarget::label),
            ["清空", "新建笔记", "搜索收藏", "打开收藏"]
        );
        let mut neighbor = note();
        neighbor.label = "其他操作".into();
        neighbor.action = ActionSpec::Notification;
        neighbor.position.as_mut().unwrap().ring = 0;
        for target in NoteTarget::ALL {
            let mut slots = [neighbor.clone(), note()];
            let mut expected = slots.clone();
            let result = target.replace(&mut slots, 1);
            if let Some(verb) = target.verb() {
                result.unwrap();
                expected[1].label = verb.wheel_label().into();
                expected[1].action = direct(verb);
            } else {
                assert!(result.is_err());
            }
            assert_eq!(slots, expected);
        }
    }

    #[test]
    fn stale_or_ambiguous_note_slots_do_not_change() {
        let mut custom = menu();
        custom.command.args.push("extra".into());
        assert!(NoteTarget::New.replace(&mut [], 0).is_err());
        for source in [
            slot("云笔记", ActionSpec::External(menu())),
            WheelSlot {
                scene: Some("work".into()),
                ..note()
            },
            WheelSlot {
                label: "笔记".into(),
                ..note()
            },
            WheelSlot {
                action: ActionSpec::External(custom),
                ..note()
            },
        ] {
            let mut slots = [source.clone()];
            assert!(NoteTarget::New.replace(&mut slots, 0).is_err());
            assert_eq!(slots, [source]);
        }
    }

    #[test]
    fn existing_names_and_renamed_plugin_actions_also_block_hidden_duplicates() {
        let mut reference = PluginActionRef::eaclip(Verb::OpenFavorites);
        reference.action_version += 1;
        reference.parameters.insert("extra".into(), true.into());
        let mut existing = slot("旧入口", ActionSpec::Plugin(reference));
        existing.position = note().position;
        existing.position.as_mut().unwrap().sector = 4;
        let mut overlay = slot("其他操作", ActionSpec::Notification);
        overlay.position = note().position;
        overlay.scene = Some("work".into());
        for other in [
            existing.clone(),
            WheelSlot {
                scene: Some("work".into()),
                ..existing.clone()
            },
            WheelSlot {
                label: " 打开收藏 ".into(),
                action: ActionSpec::Notification,
                ..existing
            },
            overlay,
        ] {
            let mut slots = [other, note()];
            let before = slots.clone();
            assert!(NoteTarget::Open.replace(&mut slots, 1).is_err());
            assert_eq!(slots, before);
        }
    }
}
