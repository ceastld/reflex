//! 只提议更换 Chrome 的普通格。场景格不参与替换，但要参与判断是否有歧义。
use super::super::{
    direct, legacy_id, retire,
    routes::{distinct_position, Route},
};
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
    match label {
        "网页收藏" => Some((Group::Page, direct(Verb::SavePageLink))),
        "搜索选中" => Some((
            Group::Search,
            ActionSpec::Selection(SearchSite::GoogleHk.action()),
        )),
        "选中收藏" => Some((Group::Copy, direct(Verb::CollectCopy))),
        "设置菜单" => Some((Group::Settings, direct(Verb::FileMenu))),
        name => browser_destination(name),
    }
}

fn browser_destination(label: &str) -> Option<(Group, ActionSpec)> {
    chrome_links::LINKS
        .into_iter()
        .chain([chrome_links::BLANK])
        .find(|choice| choice.matches(label))
        .map(|choice| (Group::Browser, choice.action()))
}

/// 命令行自行核对编辑轮盘入口，这里只检查 Chrome 的浏览器动作。
pub(super) fn scan_browser(wheel: &WheelDefinition) -> Vec<Candidate> {
    scan_with(wheel, browser_destination)
}

pub(super) fn scan(wheel: &WheelDefinition) -> Vec<Candidate> {
    scan_with(wheel, destination)
}

fn scan_with(
    wheel: &WheelDefinition,
    resolve: fn(&str) -> Option<(Group, ActionSpec)>,
) -> Vec<Candidate> {
    let Some((layout, app)) = wheel
        .app_overrides
        .iter()
        .enumerate()
        .find(|(_, app)| app.process.eq_ignore_ascii_case("chrome.exe"))
    else {
        return Vec::new();
    };
    // 名称和旧调用分别核对，不能先过滤掉自定义调用或其他标签下的同一编号。
    let entries: Vec<_> = app
        .slots
        .iter()
        .map(|slot| (legacy_id(&slot.action), resolve(slot.label.trim())))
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
        if settings {
            let mut menus = app
                .slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| retire::plugin_target(slot, Verb::FileMenu));
            if let Some((menu_index, menu)) = menus.next() {
                // 同名格或旧引用只阻止重复放置。仅有唯一、完整的普通入口时，
                // 才额外核对整个轮盘中的旧调用，允许改为本地编辑。
                if menus.next().is_none()
                    && menu.scene.is_none()
                    && menu.action == *action
                    && source.label == "设置菜单"
                    && distinct_position(&app.slots, menu_index, Route::EaClip(Verb::FileMenu))
                    && distinct_position(&app.slots, index, Route::EditWheel)
                    && retire::route_cells(wheel).contains(&(layout + 1, index, Route::EditWheel))
                {
                    found.push(Candidate {
                        index,
                        group: Group::EditWheel,
                        action: ActionSpec::EditWheel {},
                    });
                }
                continue;
            }
        }
        let rename = match group {
            Group::Page => Some(Verb::SavePageLink),
            Group::Copy => Some(Verb::CollectCopy),
            _ => None,
        };
        if let Some(verb) = rename {
            // 旧均分布局没有方位和场景，仍需核对目标标签和改名后的插件引用。
            let conflict = if source.position.is_some() {
                !distinct_position(&app.slots, index, Route::EaClip(verb))
            } else {
                app.slots
                    .iter()
                    .any(|slot| retire::plugin_target(slot, verb))
            };
            if conflict {
                continue;
            }
        }
        let conflict = entries
            .iter()
            .enumerate()
            .any(|(other, (other_id, other_target))| {
                if index == other {
                    return false;
                }
                let slot = &app.slots[other];
                if slot.action == *action {
                    return true;
                }
                if other_target.as_ref().is_some_and(|(_, a)| a == action) {
                    // 原名保留时可重复同一完整调用，改名时避免产生多个同名入口。
                    settings || rename.is_some() || slot.action != source.action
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
        assert_eq!(
            scan_browser(&wheel),
            expected
                .into_iter()
                .filter(|item| item.group == Group::Browser)
                .collect::<Vec<_>>()
        );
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

    fn with_menu() -> WheelDefinition {
        let mut wheel = fixture(&[("设置菜单", 1), ("我的文件", 2), ("保留", 3)]);
        wheel.app_overrides[1].slots[1].action = direct(Verb::FileMenu);
        wheel
    }

    #[test]
    fn only_a_verified_menu_in_chrome_enables_in_place_editing() {
        let mut wheel = with_menu();
        wheel.app_overrides[0].slots[2].action = ActionSpec::EditWheel {};
        let expected = [Candidate {
            index: 0,
            group: Group::EditWheel,
            action: ActionSpec::EditWheel {},
        }];
        assert_eq!(scan(&wheel), expected);
        wheel.app_overrides[1].slots[1].label = "文件菜单".into();
        assert_eq!(scan(&wheel), expected);
        assert!(scan_browser(&wheel).is_empty());

        // 其他布局中已停用、同编号却用于不同目的的旧调用仍有歧义。
        let alias = &mut wheel.app_overrides[0].slots[0];
        alias.label = "其他用途".into();
        let ActionSpec::External(call) = &mut alias.action else {
            panic!()
        };
        call.disabled_reason = Some("停用".into());
        assert!(scan(&wheel).is_empty());
    }

    #[test]
    fn incomplete_or_competing_menus_and_scene_overrides_do_not_offer_editing() {
        let mut wheel = with_menu();
        let ActionSpec::Plugin(reference) = &mut wheel.app_overrides[1].slots[1].action else {
            panic!()
        };
        reference.parameters.insert("extra".into(), true.into());
        assert!(scan(&wheel).is_empty());
        for index in [0, 1] {
            let mut wheel = with_menu();
            let slots = &mut wheel.app_overrides[1].slots;
            slots[2].position = slots[index].position;
            slots[2].scene = Some("work".into());
            assert!(scan(&wheel).is_empty());
            let mut wheel = with_menu();
            wheel.app_overrides[1].slots[index].scene = Some("work".into());
            assert!(scan(&wheel).is_empty());
        }
        for (label, action) in [
            ("文件菜单", ActionSpec::Notification),
            ("另一个菜单", direct(Verb::FileMenu)),
            (" 编辑轮盘 ", ActionSpec::Notification),
            ("改名", ActionSpec::EditWheel {}),
        ] {
            let mut wheel = with_menu();
            let slot = &mut wheel.app_overrides[1].slots[2];
            slot.label = label.into();
            slot.action = action;
            slot.scene = Some("work".into());
            assert!(scan(&wheel).is_empty());
        }
    }

    #[test]
    fn collection_renames_check_hidden_targets_and_still_allow_even_layouts() {
        for (label, verb) in [
            ("网页收藏", Verb::SavePageLink),
            ("选中收藏", Verb::CollectCopy),
        ] {
            let mut wheel = fixture(&[(label, 1), ("保留", 2)]);
            let slots = &mut wheel.app_overrides[1].slots;
            slots[1].action = ActionSpec::Notification;
            slots[1].scene = Some("work".into());
            slots[1].label = format!(" {} ", verb.wheel_label());
            assert!(scan(&wheel).is_empty());
            let slots = &mut wheel.app_overrides[1].slots;
            slots[1].label = "保留".into();
            slots[1].position = slots[0].position;
            assert!(scan(&wheel).is_empty());

            let mut wheel = fixture(&[(label, 1), ("保留", 2)]);
            for slot in &mut wheel.app_overrides[1].slots {
                slot.position = None;
            }
            assert_eq!(scan(&wheel)[0].action, direct(verb));
            wheel.app_overrides[1].slots[1].action = direct(verb);
            assert!(scan(&wheel).is_empty());
        }
    }
}
