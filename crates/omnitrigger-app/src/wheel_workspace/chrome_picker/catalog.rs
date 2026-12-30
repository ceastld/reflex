use crate::{
    eaclip::Verb,
    plugins::PluginActionRef,
    selection_actions::SearchSite,
    wheel_workspace::{
        browser_slots,
        chrome_links::{self, BLANK, INCOGNITO, LINKS},
        preset_action, Preset,
    },
    ActionSpec,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub label: &'static str,
    pub action: ActionSpec,
    pub group: &'static str,
    pub hint: &'static str,
    pub ring: u8,
    pub sector: u8,
}

impl Choice {
    pub(super) fn search_site(&self) -> Option<SearchSite> {
        match &self.action {
            ActionSpec::Selection(action) => SearchSite::of(action),
            _ => None,
        }
    }

    pub(super) fn page_collection(&self) -> Option<Verb> {
        match &self.action {
            ActionSpec::Plugin(reference) => {
                Verb::from_reference(reference).filter(|verb| chrome_links::page_collection(*verb))
            }
            _ => None,
        }
    }
}

pub(super) const COMMON: &str = "EaClip 常用";
pub(super) const FAVORITES: &str = "书签、收藏与笔记";

pub(super) const COMMON_ACTIONS: [(Verb, u8); 8] = [
    (Verb::FileMenu, 3),
    (Verb::ClipToggle, 4),
    (Verb::ClipShow, 5),
    (Verb::ClipboardMenu, 6),
    (Verb::SearchClipboard, 7),
    (Verb::SearchToggle, 0),
    (Verb::WindowMenu, 1),
    (Verb::TextMenu, 2),
];

pub(super) const FAVORITE_ACTIONS: [Verb; 6] = [
    Verb::Bookmarks,
    Verb::OpenFavorites,
    Verb::SearchFavorites,
    Verb::NewNote,
    Verb::SaveSelectedLink,
    Verb::SaveTypedLink,
];

fn common(verb: Verb, sector: u8) -> Choice {
    let hint = match verb {
        Verb::FileMenu => "打开日常 EaClip 的文件菜单。在 Chrome 中不附加资源管理器选区。",
        Verb::SearchToggle => "打开或收起 EaClip 聚合搜索，可查找剪贴板历史和收藏。",
        _ => chrome_links::eaclip_hint(verb).expect("常用菜单和剪贴板动作有使用提示"),
    };
    Choice {
        label: match verb {
            Verb::ClipToggle => "剪贴板",
            Verb::ClipShow => "打开剪贴板",
            _ => verb.wheel_label(),
        },
        action: ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
        group: COMMON,
        hint,
        ring: 2,
        sector,
    }
}

// 首页补位只用这两项。其余常用动作需要在选择器里单独勾选。
pub(super) fn history_choices() -> [Choice; 2] {
    [COMMON_ACTIONS[0], COMMON_ACTIONS[1]].map(|(verb, sector)| common(verb, sector))
}

pub(super) fn choices() -> Vec<Choice> {
    let mut choices = Vec::with_capacity(20 + FAVORITE_ACTIONS.len());
    // 先为整份目录分配固定方位，取消勾选不会使其余动作换位。
    let mut add = |label: &'static str, action, group: &'static str, hint: &'static str| {
        let index = choices.len() as u8;
        let (ring, sector) = if index < 4 {
            (0, index)
        } else {
            (1, index - 4)
        };
        choices.push(Choice {
            label,
            action,
            group,
            hint,
            ring,
            sector,
        });
    };
    for (slot, (label, hint)) in browser_slots().into_iter().zip([
        ("新标签", "按 Ctrl+T 新建标签页。"),
        ("前进", "按 Alt+Right 在浏览历史中前进。"),
        ("关闭标签", "按 Ctrl+W 关闭当前标签页。"),
        ("后退", "按 Alt+Left 在浏览历史中后退。"),
    ]) {
        add(label, slot.action, "标签与导航", hint);
    }
    add(
        "搜索选中",
        preset_action(&Preset::SearchSelection),
        "选区搜索",
        "选中文字会发往所选站点。支持的单个本地文档路径会直接打开。",
    );
    let [url, markdown, title_url] = LINKS;
    for (page, hint) in [
        (url, "通过连接器将当前网页的完整网址写入剪贴板。"),
        (
            markdown,
            "通过连接器将网页标题和网址写入剪贴板，格式为 Markdown 链接。",
        ),
        (
            title_url,
            "通过连接器将网页标题和完整网址分两行写入剪贴板。",
        ),
        (BLANK, "通过连接器在原窗口新建 about:blank，保留原标签页。"),
        (
            INCOGNITO,
            "通过连接器在无痕窗口打开当前网页的完整网址，保留原标签页。",
        ),
    ] {
        add(page.label, page.action(), "Chrome 连接器", hint);
    }
    for (verb, hint) in [
        (Verb::SavePageLink, chrome_links::SAVE_LINK_HINT),
        (
            Verb::CollectSelection,
            "将选中纯文本发给日常 EaClip，草稿需手动保存，不改剪贴板。",
        ),
    ] {
        add(
            verb.wheel_label(),
            ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
            "EaClip",
            hint,
        );
    }
    choices.extend(COMMON_ACTIONS.map(|(verb, sector)| common(verb, sector)));
    for (sector, verb) in FAVORITE_ACTIONS.into_iter().enumerate() {
        let hint = match verb {
            Verb::OpenFavorites => "打开 EaClip 收藏页，光标定位到搜索框。",
            Verb::SearchFavorites => "打开 EaClip 聚合搜索，只查找收藏。",
            Verb::NewNote => {
                "在 EaClip 新建空白文字草稿，写好后手动保存。需 EaClip GPUI 0.34.13 或更高版本。"
            }
            _ => chrome_links::eaclip_hint(verb).expect("书签和链接收藏动作有使用提示"),
        };
        choices.push(Choice {
            label: verb.wheel_label(),
            action: ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
            group: FAVORITES,
            hint,
            ring: 2,
            sector: sector as u8,
        });
    }
    choices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        browser_actions::{BrowserAction, BrowserCommand},
        selection_actions::SelectionAction,
    };

    #[test]
    fn fixed_positions_follow_browser_shortcuts_then_eight_distinct_page_actions() {
        let choices = choices();
        let starter = browser_slots();
        assert_eq!(starter.len(), 4);
        assert_eq!(choices.len(), 26);
        for (i, choice) in choices.iter().enumerate() {
            assert!(!choice.hint.is_empty());
            assert!(!choices[..i]
                .iter()
                .any(|other| other.action == choice.action));
            if i < 4 {
                assert_eq!((choice.ring, choice.sector), (0, i as u8));
                assert_eq!(choice.group, "标签与导航");
                assert_eq!(choice.label, starter[i].label);
                assert_eq!(choice.action, starter[i].action);
            } else if i < 12 {
                assert_eq!((choice.ring, choice.sector), (1, (i - 4) as u8));
            }
        }
        assert_eq!(choices[4].group, "选区搜索");
        assert_eq!(choices[4].label, "搜索选中");
        assert_eq!(
            choices[4].action,
            ActionSpec::Selection(SelectionAction::search())
        );
        for (choice, (label, command)) in choices[5..10].iter().zip([
            ("复制网址", BrowserCommand::CopyUrl),
            ("MD 链接", BrowserCommand::CopyMarkdown),
            ("两行链接", BrowserCommand::CopyTitleUrl),
            ("空白页", BrowserCommand::OpenBlank),
            ("无痕打开", BrowserCommand::OpenIncognito),
        ]) {
            assert_eq!(choice.group, "Chrome 连接器");
            assert_eq!(choice.label, label);
            assert_eq!(
                choice.action,
                ActionSpec::Browser(BrowserAction {
                    command,
                    profile: None
                })
            );
        }
        for (choice, verb) in choices[10..12]
            .iter()
            .zip([Verb::SavePageLink, Verb::CollectSelection])
        {
            assert_eq!(choice.group, "EaClip");
            assert_eq!(choice.label, verb.wheel_label());
            assert_eq!(
                choice.action,
                ActionSpec::Plugin(PluginActionRef::eaclip(verb))
            );
        }
    }

    #[test]
    fn common_choices_keep_home_pair_and_give_each_direct_action_its_own_direction() {
        let choices = choices();
        assert_eq!(&choices[12..14], &history_choices());
        for (choice, (label, verb, sector)) in choices[12..20].iter().zip([
            ("文件菜单", Verb::FileMenu, 3),
            ("剪贴板", Verb::ClipToggle, 4),
            ("打开剪贴板", Verb::ClipShow, 5),
            ("剪贴板菜单", Verb::ClipboardMenu, 6),
            ("搜索剪贴板", Verb::SearchClipboard, 7),
            ("聚合搜索", Verb::SearchToggle, 0),
            ("窗口菜单", Verb::WindowMenu, 1),
            ("文本菜单", Verb::TextMenu, 2),
        ]) {
            assert_eq!(choice.label, label);
            assert_eq!(choice.group, "EaClip 常用");
            assert_eq!((choice.ring, choice.sector), (2, sector));
            assert_eq!(
                choice.action,
                ActionSpec::Plugin(PluginActionRef::eaclip(verb))
            );
            assert_eq!(choice.page_collection(), None);
            assert!(!chrome_links::uses_connector(&choice.action));
            assert!(!chrome_links::needs_file_selection(&choice.action));
        }
        assert!(choices[13].hint.contains("收起"));
        assert!(choices[14].hint.contains("保持显示"));
        assert!(choices[16].hint.contains("只查找剪贴板历史"));
        assert!(choices[17].hint.contains("收藏"));
    }

    #[test]
    fn favorites_append_six_direct_actions_and_only_bookmarks_need_the_connector() {
        let choices = choices();
        let favorites = &choices[20..];
        for (sector, verb) in [
            Verb::Bookmarks,
            Verb::OpenFavorites,
            Verb::SearchFavorites,
            Verb::NewNote,
            Verb::SaveSelectedLink,
            Verb::SaveTypedLink,
        ]
        .into_iter()
        .enumerate()
        {
            let choice = &favorites[sector];
            assert_eq!(choice.group, "书签、收藏与笔记");
            assert_eq!(choice.label, verb.wheel_label());
            assert_eq!((choice.ring, choice.sector), (2, sector as u8));
            assert_eq!(
                choice.action,
                ActionSpec::Plugin(PluginActionRef::eaclip(verb))
            );
            assert_eq!(choice.page_collection(), None);
            assert_eq!(
                chrome_links::uses_connector(&choice.action),
                verb == Verb::Bookmarks
            );
            assert!(!chrome_links::needs_file_selection(&choice.action));
        }
        assert_eq!(favorites[0].hint, chrome_links::BOOKMARK_HINT);
        assert!(favorites[1].hint.contains("搜索框"));
        assert!(favorites[2].hint.contains("只查找收藏"));
        assert!(favorites[3].hint.contains("手动保存"));
        assert!(favorites[4].hint.contains("选中"));
        assert_eq!(favorites[5].hint, chrome_links::TYPED_LINK_HINT);
    }
}
