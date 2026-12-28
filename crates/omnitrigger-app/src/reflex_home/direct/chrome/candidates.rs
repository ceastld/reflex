//! 只提议更换 Chrome 的普通格。场景格不参与替换，但要参与判断是否有歧义。
use super::super::{direct, legacy_id};
use super::Group;
use crate::{
    eaclip::Verb, selection_actions::SearchSite, wheel_workspace::chrome_links,
    wheels::WheelDefinition, ActionSpec,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) index: usize,
    pub(super) group: Group,
    pub(super) action: ActionSpec,
}

fn destination(label: &str) -> Option<(Group, ActionSpec)> {
    match label.trim() {
        "网页收藏" => Some((Group::Page, direct(Verb::SavePageLink))),
        "搜索选中" => Some((
            Group::Search,
            ActionSpec::Selection(SearchSite::GoogleHk.action()),
        )),
        "选中收藏" => Some((Group::Copy, direct(Verb::CollectCopy))),
        "设置菜单" => Some((Group::Settings, direct(Verb::FileMenu))),
        name => chrome_links::LINKS
            .into_iter()
            .chain([chrome_links::BLANK])
            .find(|choice| choice.matches(name))
            .map(|choice| (Group::Browser, choice.action())),
    }
}

fn already_present(current: &ActionSpec, target: &ActionSpec) -> bool {
    match (current, target) {
        // 旧版或附带参数的同一插件入口也交给用户手动核对。
        (ActionSpec::Plugin(a), ActionSpec::Plugin(b)) => {
            a.plugin_id == b.plugin_id && a.action_id == b.action_id
        }
        _ => current == target,
    }
}

pub(super) fn scan(wheel: &WheelDefinition) -> Vec<Candidate> {
    let Some(app) = wheel.override_for_process(Some("chrome.exe")) else {
        return Vec::new();
    };
    // 名称和旧调用分别核对，不能先过滤掉自定义调用或其他标签下的同一编号。
    let entries: Vec<_> = app
        .slots
        .iter()
        .map(|slot| (legacy_id(&slot.action), destination(&slot.label)))
        .collect();
    let mut found = Vec::new();
    for (index, (id, target)) in entries.iter().enumerate() {
        let (Some(id), Some((group, action))) = (id, target) else {
            continue;
        };
        let source = &app.slots[index];
        let settings = *group == Group::Settings;
        if source.scene.is_some() || (settings && source.position.is_none()) {
            continue;
        }
        let conflict = entries
            .iter()
            .enumerate()
            .any(|(other, (other_id, other_target))| {
                if index == other {
                    return false;
                }
                let slot = &app.slots[other];
                if already_present(&slot.action, action)
                    || (settings && slot.label.trim() == Verb::FileMenu.wheel_label())
                {
                    return true;
                }
                if other_target.as_ref().is_some_and(|(_, a)| a == action) {
                    // 允许内外圈重复同一完整调用，但设置菜单必须能唯一定位。
                    settings || slot.action != source.action
                } else {
                    other_id.as_ref() == Some(id)
                }
            });
        if !conflict {
            found.push(Candidate {
                index,
                group: *group,
                action: action.clone(),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        reflex_home::direct::tests::{menu, slot},
        wheels::{WheelPosition, Wheels},
    };

    fn fixture(rows: &[(&str, u8)]) -> WheelDefinition {
        let mut wheel = Wheels::default().wheels.remove(0);
        wheel.slots = rows
            .iter()
            .enumerate()
            .map(|(index, &(label, id))| {
                let mut call = menu();
                call.command.args[0] =
                    format!("quicker:runaction:12345678-1234-4abc-8def-0123456789{id:02x}");
                let mut cell = slot(label, ActionSpec::External(call));
                cell.position = Some(WheelPosition {
                    ring: 1,
                    sector: index as u8,
                    sectors: 16,
                    half_step: true,
                });
                cell
            })
            .collect();
        for process in ["other.exe", "Chrome.EXE"] {
            wheel.copy_layout_to_application(None, process).unwrap();
        }
        wheel.validate().unwrap();
        wheel
    }

    #[test]
    fn only_chrome_ordinary_slots_use_their_original_indices_and_exact_destinations() {
        let mut wheel = fixture(&[
            ("获取网址", 1),
            ("空白页", 5),
            ("超链接md", 3),
            ("超链接两行", 4),
            ("about:blank", 5),
            ("网页收藏", 6),
            ("搜索选中", 7),
            ("选中收藏", 8),
            ("设置菜单", 9),
            ("无痕打开", 10),
            ("搜索选中（自定义）", 11),
            ("复制网址", 1),
        ]);
        wheel.slots[0].label = "文件菜单".into();
        wheel.app_overrides[0].slots[0].action = direct(Verb::FileMenu);
        wheel.app_overrides[1].slots[1].scene = Some("work".into());
        let expected = [
            (0, Group::Browser, chrome_links::LINKS[0].action()),
            (2, Group::Browser, chrome_links::LINKS[1].action()),
            (3, Group::Browser, chrome_links::LINKS[2].action()),
            (4, Group::Browser, chrome_links::BLANK.action()),
            (5, Group::Page, direct(Verb::SavePageLink)),
            (
                6,
                Group::Search,
                ActionSpec::Selection(SearchSite::GoogleHk.action()),
            ),
            (7, Group::Copy, direct(Verb::CollectCopy)),
            (8, Group::Settings, direct(Verb::FileMenu)),
            (11, Group::Browser, chrome_links::LINKS[0].action()),
        ]
        .map(|(index, group, action)| Candidate {
            index,
            group,
            action,
        });
        assert_eq!(scan(&wheel), expected);
        wheel.app_overrides.truncate(1);
        assert!(scan(&wheel).is_empty());
    }

    #[test]
    fn conflicting_ids_aliases_and_unrecognized_calls_veto_only_affected_targets() {
        let mut wheel = fixture(&[
            ("网页收藏", 1),
            ("搜索选中", 1),
            ("选中收藏", 2),
            ("自定义", 2),
            ("获取网址", 3),
            ("复制网址", 4),
            ("空白页", 5),
            ("空白页", 5),
            ("超链接md", 6),
            ("MD 链接", 6),
            ("超链接两行", 7),
        ]);
        let slots = &mut wheel.app_overrides[1].slots;
        slots[3].scene = Some("work".into());
        slots[7].action = ActionSpec::Notification;
        let ActionSpec::External(other) = &mut slots[9].action else {
            panic!()
        };
        other.command.args.push("extra".into());
        assert_eq!(
            scan(&wheel),
            [Candidate {
                index: 10,
                group: Group::Browser,
                action: chrome_links::LINKS[2].action(),
            }]
        );
    }

    #[test]
    fn renamed_targets_and_scene_references_are_not_duplicated() {
        let mut wheel = fixture(&[
            ("空白页", 1),
            ("网页收藏", 2),
            ("搜索选中", 3),
            ("选中收藏", 4),
            ("设置菜单", 5),
            ("自定义", 6),
        ]);
        for candidate in scan(&wheel) {
            let mut existing = wheel.app_overrides[1].slots[candidate.index].clone();
            existing.scene = Some("work".into());
            existing.label = "已放置".into();
            existing.action = candidate.action;
            if let ActionSpec::Plugin(reference) = &mut existing.action {
                reference.action_version += 1;
            }
            wheel.app_overrides[1].slots.push(existing);
        }
        assert!(scan(&wheel).is_empty());
    }

    #[test]
    fn settings_requires_an_explicit_position_and_no_competing_menu_even_in_scenes() {
        let mut wheel = fixture(&[("设置菜单", 1)]);
        assert_eq!(scan(&wheel).len(), 1);
        wheel.app_overrides[1].slots[0].position = None;
        assert!(scan(&wheel).is_empty());
        for label in ["设置菜单", "文件菜单"] {
            let mut wheel = fixture(&[("设置菜单", 1), (label, 1)]);
            assert!(scan(&wheel).is_empty());
            let competing = &mut wheel.app_overrides[1].slots[1];
            competing.scene = Some("work".into());
            competing.action = ActionSpec::Notification;
            assert!(scan(&wheel).is_empty());
        }
    }
}
