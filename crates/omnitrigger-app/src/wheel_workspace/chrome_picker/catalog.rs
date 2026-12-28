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

pub(super) fn history_choices() -> [Choice; 2] {
    [
        (
            "文件菜单",
            Verb::FileMenu,
            3,
            "打开日常 EaClip 的文件菜单。在 Chrome 中不附加资源管理器选区。",
        ),
        (
            "剪贴板",
            Verb::ClipToggle,
            4,
            "打开或收起日常 EaClip 的剪贴板历史。",
        ),
    ]
    .map(|(label, verb, sector, hint)| Choice {
        label,
        action: ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
        group: "EaClip 常用",
        hint,
        ring: 2,
        sector,
    })
}

pub(super) fn choices() -> Vec<Choice> {
    let mut choices = Vec::with_capacity(14);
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
    choices.extend(history_choices());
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
        assert_eq!(choices.len(), 14);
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
    fn history_choices_append_two_distinct_native_eaclip_actions() {
        let history = history_choices();
        assert_eq!(&choices()[12..], &history);
        for (choice, (label, verb, sector)) in history.iter().zip([
            ("文件菜单", Verb::FileMenu, 3),
            ("剪贴板", Verb::ClipToggle, 4),
        ]) {
            assert_eq!(choice.label, label);
            assert_eq!(choice.group, "EaClip 常用");
            assert_eq!((choice.ring, choice.sector), (2, sector));
            assert_eq!(
                choice.action,
                ActionSpec::Plugin(PluginActionRef::eaclip(verb))
            );
            assert_eq!(choice.page_collection(), None);
        }
    }
}
