use omnitrigger_actions::CatalogAction;

use crate::{
    action_packages::default_call,
    eaclip::Verb,
    plugins::{PluginActionRef, PluginCatalogAction},
    ActionSpec,
};

use super::{title_rank, Destination};

// 快搜第一页优先放日常入口。顺序不受外部动作包、插件枚举顺序和使用记录影响。
const EACLIP_ACTIONS: &[Verb] = &[
    Verb::FileMenu,
    Verb::ClipToggle,
    Verb::ClipboardMenu,
    Verb::SearchToggle,
    Verb::SearchClipboard,
    Verb::TextMenu,
    Verb::ClipShow,
    Verb::WindowMenu,
    Verb::Bookmarks,
    Verb::ReopenList,
    Verb::Reopen,
    Verb::OpenFavorites,
    Verb::SearchFavorites,
    Verb::NewNote,
    Verb::CollectSelection,
    Verb::SaveSelectedFiles,
    Verb::SavePageLink,
    Verb::SaveSelectedLink,
    Verb::SaveTypedLink,
    Verb::CollectPage,
    Verb::CollectCopy,
];

#[derive(Default, PartialEq, Eq)]
pub(super) struct EaClipShortcuts {
    unavailable_reason: Option<&'static str>,
    available: Vec<Verb>,
    needs_connector: bool,
    missing_target: bool,
}

impl EaClipShortcuts {
    pub(super) fn from_workspace(workspace: &crate::Workspace) -> Self {
        if workspace.test_data {
            return Self::default();
        }
        if workspace.plugin_settings_error.is_some() {
            return Self::blocked("无法读取插件设置，请在扩展页检查 EaClip。");
        }
        let mut shortcuts = Self::new(
            workspace.plugins.eaclip_enabled(),
            workspace.eaclip_changing,
            |reference| workspace.eaclip_verb(reference).ok(),
        );
        shortcuts.needs_connector =
            !shortcuts.available.is_empty() && !workspace.browser_connector_ui.installed();
        shortcuts
    }

    fn new(
        enabled: bool,
        changing: bool,
        resolve: impl Fn(&PluginActionRef) -> Option<Verb>,
    ) -> Self {
        // 首次启用完成前，配置里仍是未启用。
        if changing {
            return Self::blocked("EaClip 正在准备中，请稍后重新打开快搜。");
        }
        if !enabled {
            return Self::default();
        }
        Self {
            unavailable_reason: Some("EaClip 暂不可用，请在扩展页检查。"),
            available: EACLIP_ACTIONS
                .iter()
                .copied()
                .filter(|&verb| resolve(&PluginActionRef::eaclip(verb)) == Some(verb))
                .collect(),
            needs_connector: false,
            missing_target: false,
        }
    }

    fn reason(&self, verb: Verb) -> &'static str {
        if self.missing_target {
            return "未能识别原窗口，请回到目标窗口重新打开快搜。";
        }
        if self.needs_connector && verb.needs_page_connector() {
            return "网页收藏需要浏览器连接器，请先在扩展页安装。";
        }
        self.unavailable_reason
            .unwrap_or("请在日常配置的扩展页启用 EaClip。")
    }

    fn blocked(reason: &'static str) -> Self {
        Self {
            unavailable_reason: Some(reason),
            ..Self::default()
        }
    }

    pub(super) fn missing_target(&mut self) {
        if self.unavailable_reason.is_some() {
            // 运行需要原窗口。为已经安装的动作录制新触发器与原窗口无关。
            self.missing_target = true;
        }
    }

    pub(super) fn direct_query(query: &str) -> Option<Verb> {
        // 两个简短片段只在快搜中提前显示结果，面板仍允许继续筛选。
        match query.trim() {
            "文件菜" => Some(Verb::FileMenu),
            "剪贴" => Some(Verb::ClipToggle),
            term => Verb::exact_query(term),
        }
    }

    pub(super) fn protected_query(&self, query: &str) -> Option<Verb> {
        self.unavailable_reason?;
        Self::direct_query(query)
    }

    pub(super) fn refresh(&mut self, workspace: &crate::Workspace, has_target: bool) -> bool {
        if workspace.test_data {
            return false;
        }
        let mut next = Self::from_workspace(workspace);
        // 打开快搜后才停用时，本次查询不能突然变成同名旧动作。
        if self.unavailable_reason.is_some() && next.unavailable_reason.is_none() {
            next = Self::blocked("EaClip 未启用，请重新打开快搜。");
        } else if !has_target {
            next.missing_target();
        }
        if *self == next {
            return false;
        }
        *self = next;
        true
    }

    pub(super) fn lookup<'a>(
        &self,
        actions: &'a [SearchAction],
        query: &str,
    ) -> Option<Shortcut<'a>> {
        if let Some(action) = self.find(actions, query) {
            return Some(Shortcut::Run(action));
        }
        // 日常档的直连在准备中、配置异常或暂不可用时仍保留首位。
        let verb = self.protected_query(query)?;
        Some(Shortcut::Unavailable(verb, self.reason(verb)))
    }

    // 普通搜索才识别这些精确别名。按清单引用找到原动作，不把别名写入模糊关键词。
    fn find<'a>(&self, actions: &'a [SearchAction], query: &str) -> Option<&'a SearchAction> {
        self.resolve(actions, self.protected_query(query)?)
    }

    fn resolve<'a>(&self, actions: &'a [SearchAction], verb: Verb) -> Option<&'a SearchAction> {
        if self.missing_target {
            return None;
        }
        self.installed_action(actions, verb)
    }

    fn installed_action<'a>(
        &self,
        actions: &'a [SearchAction],
        verb: Verb,
    ) -> Option<&'a SearchAction> {
        if !self.available.contains(&verb) {
            return None;
        }
        let wanted = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
        actions.iter().find(|entry| entry.action == wanted)
    }

    pub(super) fn recordable(&self, actions: &[SearchAction], item: &Destination) -> Option<Verb> {
        let verb = match item {
            Destination::RunAction { action, .. } if !self.missing_target => {
                let ActionSpec::Plugin(reference) = action.as_ref() else {
                    return None;
                };
                Verb::from_reference(reference)?
            }
            Destination::EaClipUnavailable { verb, .. } if self.missing_target => *verb,
            _ => return None,
        };
        self.installed_action(actions, verb).map(|_| verb)
    }

    pub(super) fn list(&self, actions: &[SearchAction], term: &str) -> Vec<Destination> {
        let term = term.to_ascii_lowercase();
        let exact = Self::direct_query(&term);
        let mut matches = Vec::new();
        for &verb in EACLIP_ACTIONS {
            let action = self.resolve(actions, verb);
            let preferred = exact == Some(verb) || term == verb.id() || term == verb.wheel_label();
            if !preferred
                && !term.split_whitespace().all(|word| {
                    verb.wheel_label().contains(word)
                        || verb.id().contains(word)
                        || action.is_some_and(|entry| entry.title_key.contains(word))
                })
            {
                continue;
            }
            let item = match action {
                Some(entry) => entry.destination(),
                None => Destination::EaClipUnavailable {
                    verb,
                    reason: self.reason(verb),
                },
            };
            matches.push((!preferred, item));
        }
        matches.sort_by_key(|(other, _)| *other);
        matches.into_iter().map(|(_, item)| item).collect()
    }
}

pub(super) enum Shortcut<'a> {
    Run(&'a SearchAction),
    Unavailable(Verb, &'static str),
}

impl Shortcut<'_> {
    pub(super) fn promote(self, items: &mut Vec<Destination>) {
        match self {
            Self::Run(action) => action.promote(items),
            Self::Unavailable(verb, reason) => {
                let unavailable = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
                items.retain(|item| {
                    !matches!(item, Destination::RunAction { action, .. }
                    if action.as_ref() == &unavailable)
                });
                items.insert(0, Destination::EaClipUnavailable { verb, reason });
            }
        }
        // 缩写可能只匹配到动作包，直连是随后补入的。混排时不用包自填的名称证明来源。
        for item in items {
            let Destination::RunAction {
                provider, action, ..
            } = item
            else {
                continue;
            };
            if let ActionSpec::Invoke(call) = action.as_ref() {
                let source = crate::legacy_wheel::source_label(action).unwrap_or("动作包");
                *provider = if call.validate().is_ok() {
                    format!("{source} · {} / {}", call.package_id, call.action_id)
                } else {
                    source.into()
                };
            }
        }
    }
}

pub(super) struct SearchAction {
    title: String,
    provider: String,
    action: ActionSpec,
    title_key: String,
    search_key: String,
}

impl SearchAction {
    fn destination(&self) -> Destination {
        Destination::RunAction {
            title: self.title.clone(),
            provider: self.provider.clone(),
            action: Box::new(self.action.clone()),
        }
    }

    fn promote(&self, items: &mut Vec<Destination>) {
        let mut first = None;
        items.retain(|item| {
            if matches!(item, Destination::RunAction { action, .. } if action.as_ref() == &self.action) {
                first.get_or_insert_with(|| item.clone());
                return false;
            }
            true
        });
        items.insert(0, first.unwrap_or_else(|| self.destination()));
    }

    pub(super) fn from_selection(action: crate::selection_actions::SelectionAction) -> Self {
        let title = action.detail();
        let keywords = action.keywords();
        let provider = match action {
            crate::selection_actions::SelectionAction::OpenLinks {} => "内置选区操作",
            crate::selection_actions::SelectionAction::SearchPrefixOrOpenFile { .. } => {
                "内置 · 最多前 128 个 UTF-16 单元"
            }
            crate::selection_actions::SelectionAction::SearchOrOpenFile { .. } => {
                "内置 · 本地文档直接打开"
            }
        };
        Self::new(
            &title,
            provider,
            ActionSpec::Selection(action),
            keywords.into(),
        )
    }

    pub(super) fn from_chrome_page(page: crate::wheel_workspace::chrome_links::PageChoice) -> Self {
        Self::new(
            page.command.label(),
            "Chrome",
            page.action(),
            page.keywords(),
        )
    }

    pub(super) fn from_package(action: &CatalogAction) -> Self {
        let title = &action.definition.title;
        let provider = &action.package_name;
        let keywords = format!(
            "{provider} / {title} {} {}",
            action.package_id, action.definition.id
        );
        Self::new(
            title,
            provider,
            ActionSpec::Invoke(default_call(action)),
            keywords,
        )
    }

    pub(super) fn from_plugin(action: &PluginCatalogAction) -> Self {
        let title = &action.title;
        let provider = match Verb::from_reference(&action.reference) {
            Some(Verb::CollectSelection) => "EaClip · 只读选中文字，不发送 Ctrl+C",
            Some(Verb::CollectCopy) => "EaClip · Ctrl+C 会改写剪贴板",
            Some(Verb::SaveSelectedLink) => "EaClip · 只读所选网址，核对后保存",
            Some(Verb::SaveTypedLink) => "EaClip · 手动输入网址，确认后保存链接",
            Some(Verb::SaveSelectedFiles) => {
                "EaClip · 桌面或资源管理器，核对后只收藏路径，不模拟复制"
            }
            _ => &action.plugin_name,
        };
        let keywords = format!(
            "{provider} {title} {} {} {}",
            action.reference.plugin_id, action.reference.action_id, action.description
        );
        Self::new(
            title,
            provider,
            ActionSpec::Plugin(action.reference.clone()),
            keywords,
        )
    }

    fn new(title: &str, provider: &str, action: ActionSpec, keywords: String) -> Self {
        Self {
            title: title.to_owned(),
            provider: provider.to_owned(),
            title_key: title.to_lowercase(),
            search_key: keywords.to_lowercase(),
            action,
        }
    }
}

pub(super) fn matching_actions(actions: &[SearchAction], query: &str) -> Vec<Destination> {
    if query.is_empty() {
        return Vec::new();
    }
    let query = query.to_lowercase();
    let mut matches: Vec<_> = actions
        .iter()
        .filter(|action| {
            query
                .split_whitespace()
                .all(|word| action.search_key.contains(word))
        })
        .collect();
    matches.sort_by_key(|action| title_rank(&action.title_key, &query));

    // 不同包可以有一样的显示名。直接运行前要让用户能区分同名结果。
    let mut labels = std::collections::HashMap::new();
    for action in &matches {
        *labels.entry((&action.provider, &action.title)).or_insert(0) += 1;
    }
    matches
        .into_iter()
        .map(|action| Destination::RunAction {
            title: action.title.clone(),
            provider: if labels[&(&action.provider, &action.title)] > 1 {
                match &action.action {
                    ActionSpec::Invoke(call) => format!(
                        "{} · {} / {}",
                        action.provider, call.package_id, call.action_id
                    ),
                    ActionSpec::Plugin(reference) => format!(
                        "{} · {} / {}",
                        action.provider, reference.plugin_id, reference.action_id
                    ),
                    _ => action.provider.clone(),
                }
            } else {
                action.provider.clone()
            },
            action: Box::new(action.action.clone()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        plugins::Plugins,
        quick_search::{Results, SearchIndex, SearchTrigger},
        Page,
    };

    use omnitrigger_actions::{ActionCall, ActionDefinition};

    fn package(id: &str, title: &str) -> CatalogAction {
        CatalogAction {
            package_id: id.into(),
            package_name: "工具包".into(),
            package_version: "2.0.0".into(),
            definition: ActionDefinition {
                id: "format-json".into(),
                title: title.into(),
                version: 3,
                runtime: "script".into(),
                entry: "main.mjs".into(),
                single_instance: true,
                allow_binding_reentry: false,
            },
        }
    }

    #[test]
    fn selection_actions_show_the_search_destination_and_offer_both_link_names() {
        use crate::selection_actions::SelectionAction;
        let actions = [SelectionAction::search(), SelectionAction::OpenLinks {}]
            .map(SearchAction::from_selection);
        let found = matching_actions(&actions, "搜索选中");
        assert!(
            matches!(found.as_slice(), [Destination::RunAction {title, provider, ..}]
            if title.contains("www.google.com") && provider.contains("文档直接打开"))
        );
        for query in ["打开网页", "打开选中网址"] {
            let found = matching_actions(&actions, query);
            assert!(
                matches!(found.as_slice(), [Destination::RunAction {action, ..}]
                if matches!(action.as_ref(), ActionSpec::Selection(SelectionAction::OpenLinks {})))
            );
        }
    }

    #[test]
    fn chrome_link_results_preserve_the_requested_format_and_require_the_original_target() {
        let actions =
            crate::wheel_workspace::chrome_links::LINKS.map(SearchAction::from_chrome_page);
        for (i, query) in ["获取网址", "chrome Markdown", "两行链接"]
            .iter()
            .enumerate()
        {
            let results = matching_actions(&actions, query);
            let [Destination::RunAction { action, .. }] = results.as_slice() else {
                panic!("应找到唯一的网页复制动作");
            };
            assert_eq!(
                action.as_ref(),
                &crate::wheel_workspace::chrome_links::LINKS[i].action()
            );
            assert!(
                matches!(action.as_ref(), ActionSpec::Browser(browser) if browser.command.needs_target())
            );
        }
    }

    #[test]
    fn eaclip_note_results_use_distinct_fixed_actions() {
        let actions = Plugins::default()
            .catalogue()
            .iter()
            .map(SearchAction::from_plugin)
            .collect::<Vec<_>>();
        for (query, verb) in [
            ("新建笔记", Verb::NewNote),
            ("搜索收藏", Verb::SearchFavorites),
            ("打开收藏", Verb::OpenFavorites),
        ] {
            let found = matching_actions(&actions, query);
            let [Destination::RunAction {
                action, provider, ..
            }] = found.as_slice()
            else {
                panic!("{query} 应唯一命中 EaClip 动作");
            };
            assert_eq!(provider, "EaClip");
            assert_eq!(
                action.as_ref(),
                &ActionSpec::Plugin(PluginActionRef::eaclip(verb))
            );
        }
    }

    fn shortcut_index(plugins: &Plugins, test_data: bool) -> SearchIndex {
        SearchIndex {
            actions: plugins
                .catalogue()
                .iter()
                .map(SearchAction::from_plugin)
                .collect(),
            eaclip_shortcuts: EaClipShortcuts::new(
                !test_data && plugins.eaclip_enabled(),
                false,
                |reference| plugins.eaclip_verb(reference, test_data).ok(),
            ),
            ..Default::default()
        }
    }

    fn destinations(index: &SearchIndex, query: &str) -> Vec<Destination> {
        let Results::Destinations(items) = index.results(query) else {
            panic!("应返回可选条目：{query}")
        };
        items
    }

    #[test]
    fn direct_aliases_label_packages_even_when_only_the_package_matches_the_abbreviation() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let mut index = shortcut_index(&plugins, false);
        let mut package = package("examples.wjcd", "文件菜单");
        package.package_name = "EaClip".into();
        index
            .actions
            .insert(0, SearchAction::from_package(&package));
        let old = ActionSpec::Invoke(default_call(&package));
        let direct = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
        for blocked in [false, true] {
            if blocked {
                index.eaclip_shortcuts.missing_target();
            }
            for query in [" WjCd ", "文件菜单"] {
                let items = destinations(&index, query);
                if blocked {
                    assert!(matches!(
                        items[0],
                        Destination::EaClipUnavailable {
                            verb: Verb::FileMenu,
                            ..
                        }
                    ));
                } else {
                    assert!(
                        matches!(&items[0], Destination::RunAction { action, .. } if **action == direct)
                    );
                }
                assert!(items[1..].iter().any(|item| matches!(item,
                    Destination::RunAction { title, action, provider }
                        if title == "文件菜单" && **action == old
                        && provider == "动作包 · examples.wjcd / format-json")));
            }
            for query in ["wjc", "动作：wjcd"] {
                assert!(destinations(&index, query).iter().any(|item| matches!(item,
                    Destination::RunAction { action, provider, .. }
                        if **action == old && provider == "EaClip")));
            }
        }
    }

    #[test]
    fn direct_clipboard_results_keep_call_order_and_never_use_parameters_or_paths_as_source() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let mut index = shortcut_index(&plugins, false);
        for id in ["examples.n10-rust", "another", "invalid/path"] {
            let mut entry = package(id, "JTB");
            entry.definition.id = "toggle".into();
            entry.definition.version = 1;
            let mut action = SearchAction::from_package(&entry);
            let ActionSpec::Invoke(call) = &mut action.action else {
                unreachable!()
            };
            call.input = serde_json::json!({"dataRoot": "private/path"});
            index.actions.push(action);
        }
        let items = destinations(&index, "jtb");
        let providers: Vec<_> = items
            .iter()
            .filter_map(|item| match item {
                Destination::RunAction { provider, .. } => Some(provider.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            providers,
            [
                "EaClip",
                "旧动作包 · examples.n10-rust / toggle",
                "动作包 · another / toggle",
                "动作包",
            ]
        );
    }

    #[test]
    fn eaclip_shortcuts_promote_one_manifest_action_and_keep_other_matches() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 8)));
        let mut index = shortcut_index(&plugins, false);
        let mut bindings = crate::settings::defaults();
        for (i, title) in [
            "切换剪贴板历史",
            "文件菜单",
            "新建笔记",
            "搜索收藏",
            "打开收藏",
        ]
        .into_iter()
        .enumerate()
        {
            bindings[i].message = title.into();
            index
                .triggers
                .push(SearchTrigger::from_binding(&bindings[i]));
            index
                .actions
                .insert(0, SearchAction::from_package(&package("legacy", title)));
        }
        for (query, verb, i) in [
            ("剪贴板", Verb::ClipToggle, 0),
            ("剪贴板历史", Verb::ClipToggle, 0),
            ("切换剪贴板历史", Verb::ClipToggle, 0),
            ("文件菜单", Verb::FileMenu, 1),
            ("新建笔记", Verb::NewNote, 2),
            ("搜索收藏", Verb::SearchFavorites, 3),
            ("打开收藏", Verb::OpenFavorites, 4),
        ] {
            let items = destinations(&index, query);
            let expected = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            assert!(
                matches!(&items[0], Destination::RunAction { action, provider, .. }
                if action.as_ref() == &expected && provider == "EaClip"),
                "{query}"
            );
            assert!(!items[1..].iter().any(|item| matches!(item,
                Destination::RunAction { action, .. } if action.as_ref() == &expected)));
            assert!(items.contains(&Destination::Trigger(bindings[i].spec.id)));
            assert!(items
                .iter()
                .any(|item| matches!(item, Destination::RunAction { action, .. }
                if matches!(action.as_ref(), ActionSpec::Invoke(_)))));
            if query == "剪贴板" {
                assert_eq!(items[1], Destination::Page(Page::TextHistory));
            }
        }
    }

    #[test]
    fn aggregate_search_promotes_only_the_daily_manifest_action_and_keeps_namesakes() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 9)));
        let mut binding = crate::settings::defaults().remove(0);
        binding.message = "切换聚合搜索".into();
        let expected = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchToggle));
        for test_data in [false, true] {
            let mut index = shortcut_index(&plugins, test_data);
            index.triggers.push(SearchTrigger::from_binding(&binding));
            index.actions.insert(
                0,
                SearchAction::from_package(&package("legacy", &binding.message)),
            );
            for query in ["聚合搜索", "切换聚合搜索"] {
                let items = destinations(&index, query);
                let trigger = Destination::Trigger(binding.spec.id);
                if test_data {
                    assert_eq!(items[0], trigger);
                } else {
                    assert!(matches!(&items[0],
                        Destination::RunAction { action, provider, .. }
                            if action.as_ref() == &expected && provider == "EaClip"));
                    assert!(!items[1..].iter().any(|item| matches!(item,
                        Destination::RunAction { action, .. } if action.as_ref() == &expected)));
                    assert!(items.contains(&trigger));
                }
                assert!(items.iter().any(|item| matches!(item,
                    Destination::RunAction { action, .. } if matches!(action.as_ref(), ActionSpec::Invoke(_)))));
            }
        }
    }

    #[test]
    fn panel_queries_share_only_exact_daily_shortcuts() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 8)));
        let index = shortcut_index(&plugins, false);
        for (query, verb) in [
            ("\u{3000}文件菜单 ", Verb::FileMenu),
            ("打开文件菜单", Verb::FileMenu),
            ("  WenJianCaiDan ", Verb::FileMenu),
            (" WjCd\t", Verb::FileMenu),
            ("剪贴板", Verb::ClipToggle),
            ("独立剪贴板", Verb::ClipToggle),
            ("JianTieBan", Verb::ClipToggle),
            (" 剪贴板历史", Verb::ClipToggle),
            ("切换剪贴板历史 ", Verb::ClipToggle),
            ("\tJtB\u{3000}", Verb::ClipToggle),
            (" 打开剪贴板", Verb::ClipShow),
            ("打开剪贴板历史 ", Verb::ClipShow),
            ("\tDkJtB\u{3000}", Verb::ClipShow),
            ("搜索剪贴板", Verb::SearchClipboard),
            ("剪贴板搜索", Verb::SearchClipboard),
            ("搜索剪贴板历史", Verb::SearchClipboard),
            (" SsJtB ", Verb::SearchClipboard),
            ("JtBsS", Verb::SearchClipboard),
        ] {
            assert_eq!(Verb::panel_query(query), Some(verb));
            assert!(matches!(&destinations(&index, query)[0],
                Destination::RunAction { action, .. }
                    if action.as_ref() == &ActionSpec::Plugin(PluginActionRef::eaclip(verb))));
        }
        for query in [
            "",
            "  ",
            "文件",
            "剪贴",
            "文件菜",
            "wenjiancaidanx",
            "jiantieban 1",
            "剪贴板查看器",
            "剪贴板 历史",
            "打开剪贴板设置",
            "打开 剪贴板",
            "dkjtbx",
            "动作：dkjtb",
            "wjc",
            "jtbx",
            "wjcd 1",
            "动作：jtb",
            "新建笔记",
            "xjbj",
            "fzsc",
            "聚合搜索",
            "切换聚合搜索",
            "jhss",
        ] {
            assert_eq!(Verb::panel_query(query), None, "{query}");
        }
        for (allowed, enabled, disabled) in [
            (Verb::ClipToggle, "jtb", "wjcd"),
            (Verb::FileMenu, "wjcd", "jtb"),
            (Verb::ClipShow, "dkjtb", "jtb"),
            (Verb::ClipToggle, "jtb", "dkjtb"),
            (Verb::SearchClipboard, "ssjtb", "jhss"),
            (Verb::SearchToggle, "jhss", "jtbss"),
        ] {
            let shortcuts = EaClipShortcuts::new(true, false, |reference| {
                Verb::from_reference(reference).filter(|verb| *verb == allowed)
            });
            assert!(shortcuts.find(&index.actions, enabled).is_some());
            assert!(shortcuts.find(&index.actions, disabled).is_none());
        }
    }

    #[test]
    fn menu_shortcuts_require_their_own_reference_and_never_promote_a_namesake() {
        for (verb, title, alias, other) in [
            (Verb::ClipboardMenu, "剪贴板菜单", "JtBcD", "ckcd"),
            (Verb::WindowMenu, "窗口菜单", "CkCd", "jtbcd"),
            (Verb::TextMenu, "文本菜单", "WbCd", "jtbcd"),
        ] {
            let mut index = shortcut_index(&Plugins::default(), false);
            index.eaclip_shortcuts = EaClipShortcuts::new(true, false, |reference| {
                Verb::from_reference(reference).filter(|found| *found == verb)
            });
            let direct = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            let mut legacy = package(&format!("legacy.{}", alias.to_lowercase()), title);
            legacy.package_name = "EaClip".into();
            index.actions.insert(0, SearchAction::from_package(&legacy));
            let old = ActionSpec::Invoke(default_call(&legacy));
            for query in [title, alias] {
                assert_eq!(Verb::panel_query(query), None);
                let items = destinations(&index, query);
                assert!(
                    matches!(&items[0], Destination::RunAction { action, .. } if **action == direct)
                );
                assert!(items[1..].iter().any(|item| matches!(item,
                    Destination::RunAction { action, provider, .. }
                        if **action == old && provider.starts_with("动作包 · legacy."))));
            }
            for query in [other, "jtb", "dkjtb", "wjcd"] {
                assert!(matches!(&destinations(&index, query)[0],
                    Destination::EaClipUnavailable { verb: missing, .. } if *missing != verb));
            }
            index.actions.retain(|entry| entry.action != direct);
            for query in [title, alias] {
                assert!(matches!(&destinations(&index, query)[0],
                    Destination::EaClipUnavailable { verb: missing, .. } if *missing == verb));
            }
        }
    }

    #[test]
    fn clipboard_search_never_falls_back_to_aggregate_search_or_a_package() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let mut index = shortcut_index(&plugins, false);
        let direct = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchClipboard));
        let legacy = package("legacy", "搜索剪贴板");
        index.actions.insert(0, SearchAction::from_package(&legacy));
        let items = destinations(&index, "搜索剪贴板");
        assert!(matches!(&items[0], Destination::RunAction { action, .. } if **action == direct));
        assert!(items[1..].iter().any(|item| matches!(item,
            Destination::RunAction { action, .. } if **action == ActionSpec::Invoke(default_call(&legacy)))));
        assert_eq!(
            scoped_verbs(&index, "ea:搜索剪贴板"),
            [Verb::SearchClipboard]
        );

        index.actions.retain(|entry| entry.action != direct);
        assert!(index
            .eaclip_shortcuts
            .find(&index.actions, "jhss")
            .is_some());
        for query in ["搜索剪贴板", "ssjtb", "jtbss", "ea:搜索剪贴板"] {
            assert!(matches!(
                &destinations(&index, query)[0],
                Destination::EaClipUnavailable {
                    verb: Verb::SearchClipboard,
                    ..
                }
            ));
        }
    }

    #[test]
    fn open_clipboard_keeps_namesakes_and_never_falls_back_to_toggle() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 9)));
        let mut index = shortcut_index(&plugins, false);
        let legacy = package("legacy", "打开剪贴板历史");
        index.actions.insert(0, SearchAction::from_package(&legacy));
        let old = ActionSpec::Invoke(default_call(&legacy));
        let show = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipShow));
        let toggle = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle));
        for query in ["打开剪贴板", "打开剪贴板历史"] {
            let items = destinations(&index, query);
            assert!(matches!(&items[0], Destination::RunAction { action, .. } if **action == show));
            assert!(items[1..].iter().any(|item| matches!(item,
                Destination::RunAction { action, .. } if **action == old)));
            assert!(!items[1..].iter().any(|item| matches!(item,
                Destination::RunAction { action, .. } if **action == show)));
        }
        index.actions.retain(|entry| entry.action != show);
        for query in ["打开剪贴板", "打开剪贴板历史", "dkjtb"] {
            assert!(matches!(
                &destinations(&index, query)[0],
                Destination::EaClipUnavailable {
                    verb: Verb::ClipShow,
                    ..
                }
            ));
        }
        for query in ["剪贴板", "剪贴板历史", "jtb"] {
            assert!(matches!(&destinations(&index, query)[0],
                Destination::RunAction { action, .. } if **action == toggle));
        }
    }

    #[test]
    fn collection_shortcuts_require_their_own_exact_manifest_action() {
        for (verb, aliases, other, hint) in [
            (
                Verb::CollectSelection,
                &["选中收藏", "只读文字收藏", " XzSc "][..],
                "fzsc",
                "只读选中文字，不发送 Ctrl+C",
            ),
            (
                Verb::CollectCopy,
                &["复制选区收藏", " FzSc "][..],
                "xzsc",
                "Ctrl+C 会改写剪贴板",
            ),
            (
                Verb::SaveSelectedFiles,
                &["收藏选中文件", " WjSc "][..],
                "fzsc",
                "核对后只收藏路径，不模拟复制",
            ),
            (
                Verb::SaveTypedLink,
                &["手动收藏网址", " SdScWz "][..],
                "wjsc",
                "手动输入网址，确认后保存链接",
            ),
        ] {
            let mut index = shortcut_index(&Plugins::default(), false);
            index.eaclip_shortcuts = EaClipShortcuts::new(true, false, |reference| {
                Verb::from_reference(reference).filter(|resolved| *resolved == verb)
            });
            let expected = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            for &query in aliases {
                let legacy = package("legacy", query.trim());
                let old = ActionSpec::Invoke(default_call(&legacy));
                index.actions.insert(0, SearchAction::from_package(&legacy));
                let items = destinations(&index, query);
                assert!(
                    matches!(&items[0], Destination::RunAction { action, provider, .. }
                    if **action == expected && provider.contains(hint)),
                    "{query}"
                );
                assert!(items[1..].iter().any(|item| matches!(item,
                    Destination::RunAction { action, .. } if **action == old)));
                assert!(!items[1..].iter().any(|item| matches!(item,
                    Destination::RunAction { action, .. } if **action == expected)));
            }
            assert!(matches!(&destinations(&index, other)[0],
                Destination::EaClipUnavailable { verb: blocked, .. } if *blocked != verb));
            index.actions.retain(|entry| entry.action != expected);
            for &query in aliases {
                assert!(matches!(&destinations(&index, query)[0],
                    Destination::EaClipUnavailable { verb: blocked, .. } if *blocked == verb));
            }
        }
    }

    #[test]
    fn eaclip_shortcuts_only_expand_exact_aliases_in_unscoped_queries() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 8)));
        let mut index = shortcut_index(&plugins, false);
        let original = shortcut_index(&plugins, true);
        for (query, verb) in [
            ("JtB", Verb::ClipToggle),
            ("DKJTB", Verb::ClipShow),
            ("WJCD", Verb::FileMenu),
            (" JtBcD ", Verb::ClipboardMenu),
            ("\tCkCd\u{3000}", Verb::WindowMenu),
            (" SsJtB ", Verb::SearchClipboard),
            ("JtBsS", Verb::SearchClipboard),
            (" WbCd ", Verb::TextMenu),
            (" JhSs ", Verb::SearchToggle),
            ("WySc", Verb::SavePageLink),
            ("XzLj", Verb::SaveSelectedLink),
            ("SdScWz", Verb::SaveTypedLink),
            ("XzSc", Verb::CollectSelection),
            ("FzSc", Verb::CollectCopy),
            ("WjSc", Verb::SaveSelectedFiles),
            ("XjBj", Verb::NewNote),
            ("SSSC", Verb::SearchFavorites),
            ("DksC", Verb::OpenFavorites),
            (" SqCd ", Verb::Bookmarks),
            ("CkLb", Verb::ReopenList),
        ] {
            assert!(matches!(destinations(&index, query).as_slice(),
                [Destination::RunAction { action, .. }]
                    if action.as_ref() == &ActionSpec::Plugin(PluginActionRef::eaclip(verb))));
        }
        for query in [
            "jt",
            "wj",
            "wjc",
            "文件",
            "剪贴板设置",
            "jiantieban 1",
            "wenjiancaidanx",
            "动作：打开文件菜单",
            "动作：sqcd",
            "cklb 1",
            "jtbx",
            "dkjt",
            "dkjtb 1",
            "动作：打开剪贴板历史",
            "应用: dkjtb",
            "wjcd 1",
            "jtbcdx",
            "jtbcd 1",
            "ckc",
            "ckcd 1",
            "ssjt",
            "ssjtb 1",
            "jtbssx",
            "搜索剪贴板设置",
            "动作：ssjtb",
            "应用: jtbss",
            "wbc",
            "wbcd 1",
            "动作：文本菜单",
            "动作：jtbcd",
            "应用: ckcd",
            "动作: 窗口菜单",
            "动作: 剪贴板菜单",
            "聚合",
            "聚合搜索框",
            "jhss 1",
            "jhs",
            "动作: 聚合搜索",
            "动作：jhss",
            "wysc 1",
            "xzlj 1",
            "sdscw",
            "sdscwz 1",
            "手动收藏网址设置",
            "动作: sdscwz",
            "应用：sdscwz",
            "动作: xzlj",
            "动作: wysc",
            "网页收藏",
            "选中收藏夹",
            "只读文字",
            "xzsc 1",
            "动作: 选中收藏",
            "动作: xzsc",
            "动作: fzsc",
            "fzsc 1",
            "动作: wjsc",
            "应用：wjsc",
            "wjsc 1",
            "收藏文件",
            "云笔记",
            "笔记",
            "收藏",
            "xjb",
            "sssc 1",
            "dkscx",
            "动作: xjbj",
            "收藏：sssc",
            "应用: dksc",
            "动作：打开收藏",
            "剪贴板查看器",
            "剪贴板:",
            "剪贴板：jtb",
            "动作: 剪贴板",
            "动作：wjcd",
            "系统设置: 剪贴板",
            "应用: jtb",
            "工具: 文件菜单",
        ] {
            assert!(index.results(query) == original.results(query), "{query}");
        }
        index
            .actions
            .push(SearchAction::from_package(&package("legacy", "JTB")));
        assert!(matches!(destinations(&index, "jtb").as_slice(),
            [Destination::RunAction { provider, .. }, Destination::RunAction { action, .. }]
                if provider == "EaClip" && matches!(action.as_ref(), ActionSpec::Invoke(_))));
    }

    #[test]
    fn quick_search_file_and_clipboard_terms_promote_only_the_intended_direct_action() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        for (term, verb) in [
            ("文件菜", Verb::FileMenu),
            ("打开文件菜单", Verb::FileMenu),
            ("  WenJianCaiDan ", Verb::FileMenu),
            ("剪贴", Verb::ClipToggle),
            ("独立剪贴板", Verb::ClipToggle),
            ("JianTieBan", Verb::ClipToggle),
        ] {
            let mut index = shortcut_index(&plugins, false);
            let old = package("legacy", term.trim());
            index.actions.insert(0, SearchAction::from_package(&old));
            let items = destinations(&index, term);
            assert!(
                matches!(&items[0], Destination::RunAction { action, .. }
                if **action == ActionSpec::Plugin(PluginActionRef::eaclip(verb))),
                "{term}"
            );
            assert!(items[1..].iter().any(|item| matches!(item,
                Destination::RunAction { action, .. }
                if **action == ActionSpec::Invoke(default_call(&old)))));
            index.eaclip_shortcuts.missing_target();
            assert!(matches!(&destinations(&index, term)[0],
                Destination::EaClipUnavailable { verb: found, .. } if *found == verb));
        }
    }

    fn scoped_verbs(index: &SearchIndex, query: &str) -> Vec<Verb> {
        destinations(index, query)
            .into_iter()
            .map(|item| {
                let Destination::RunAction { action, .. } = item else {
                    panic!("{query} 应只返回可用的 EaClip 动作")
                };
                let ActionSpec::Plugin(reference) = action.as_ref() else {
                    panic!("{query} 不应包含动作包")
                };
                Verb::from_reference(reference).expect("引用必须与 EaClip 清单完全一致")
            })
            .collect()
    }

    #[test]
    fn eaclip_scope_lists_only_manifest_actions_and_filters_by_alias_title_and_id() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let mut index = shortcut_index(&plugins, false);
        let mut old = package("legacy", "文件菜单");
        old.package_name = "EaClip".into();
        index.actions.insert(0, SearchAction::from_package(&old));
        let all = scoped_verbs(&index, "ea:");
        assert_eq!(all.len(), 21);
        assert_eq!(
            all[..6],
            [
                Verb::FileMenu,
                Verb::ClipToggle,
                Verb::ClipboardMenu,
                Verb::SearchToggle,
                Verb::SearchClipboard,
                Verb::TextMenu,
            ]
        );
        for verb in crate::eaclip::HISTORY_VERBS
            .into_iter()
            .chain(crate::eaclip::WHEEL_VERBS)
        {
            assert!(all.contains(&verb), "{verb:?}");
        }
        assert_eq!(scoped_verbs(&index, "  EaCLip：  "), all);
        for (term, verb) in [
            ("EA：WjCd", Verb::FileMenu),
            ("eaclip: jtb", Verb::ClipToggle),
            ("ea: sqcd", Verb::Bookmarks),
            ("ea: cklb", Verb::ReopenList),
            ("ea: ssjtb", Verb::SearchClipboard),
            ("EaClip：JtBsS", Verb::SearchClipboard),
            ("ea: search-clipboard", Verb::SearchClipboard),
            ("ea: 菜单 文本", Verb::TextMenu),
            ("ea: wbcd", Verb::TextMenu),
            ("ea: text-menu", Verb::TextMenu),
            ("ea: collect-page", Verb::CollectPage),
            ("ea: file-menu", Verb::FileMenu),
        ] {
            assert_eq!(scoped_verbs(&index, term).first(), Some(&verb), "{term}");
        }
        let clipboard = scoped_verbs(&index, "ea: 剪贴板");
        assert_eq!(clipboard.first(), Some(&Verb::ClipToggle));
        assert!(clipboard.contains(&Verb::ClipboardMenu));
        assert!(clipboard.contains(&Verb::SearchClipboard));
        assert!(scoped_verbs(&index, "ea: 文件").contains(&Verb::FileMenu));
        let menus = scoped_verbs(&index, "ea: 菜单 文件");
        assert!(menus.contains(&Verb::FileMenu));
        assert!(!menus.contains(&Verb::ClipboardMenu));
        assert!(scoped_verbs(&index, "ea: legacy").is_empty());
    }

    #[test]
    fn eaclip_recording_requires_a_real_installed_action_but_no_paste_target() {
        let mut plugins = Plugins::default();
        let disabled = shortcut_index(&plugins, false);
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let mut index = shortcut_index(&plugins, false);
        let items = destinations(&index, "ea:");
        assert_eq!(items.len(), EACLIP_ACTIONS.len());
        let record = |index: &SearchIndex, item: &Destination| {
            index.eaclip_shortcuts.recordable(&index.actions, item)
        };
        for (item, &verb) in items.iter().zip(EACLIP_ACTIONS) {
            assert_eq!(record(&index, item), Some(verb));
            assert_eq!(record(&disabled, item), None);
        }
        let same_name = SearchAction::from_package(&package("legacy", "文件菜单")).destination();
        assert_eq!(record(&index, &same_name), None);
        assert_eq!(record(&index, &Destination::Trigger(7)), None);
        let mut tampered = items[0].clone();
        let Destination::RunAction { action, .. } = &mut tampered else {
            panic!()
        };
        let ActionSpec::Plugin(reference) = action.as_mut() else {
            panic!()
        };
        reference.action_version += 1;
        assert_eq!(record(&index, &tampered), None);
        index.eaclip_shortcuts.missing_target();
        assert_eq!(record(&index, &items[0]), None);
        let blocked = destinations(&index, "ea:");
        assert_eq!(blocked.len(), items.len());
        for (item, &verb) in blocked.iter().zip(EACLIP_ACTIONS) {
            assert!(matches!(item, Destination::EaClipUnavailable { .. }));
            assert_eq!(record(&index, item), Some(verb));
        }
        index.actions.clear();
        assert_eq!(record(&index, &blocked[0]), None);
    }

    #[test]
    fn eaclip_scope_rejects_namesakes_and_changed_references_even_without_a_working_host() {
        let mut plugins = Plugins::default();
        let disabled = shortcut_index(&plugins, false);
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let test_profile = shortcut_index(&plugins, true);
        let mut index = shortcut_index(&plugins, false);
        for mut inactive in [disabled, test_profile] {
            inactive.actions.insert(
                0,
                SearchAction::from_package(&package("legacy", "文件菜单")),
            );
            for query in ["ea:", "eaclip：文件菜单"] {
                assert!(destinations(&inactive, query)
                    .iter()
                    .all(|item| matches!(item, Destination::EaClipUnavailable { .. })));
            }
        }
        index.actions.insert(
            0,
            SearchAction::from_package(&package("legacy", "文件菜单")),
        );
        for entry in &mut index.actions {
            if let ActionSpec::Plugin(reference) = &mut entry.action {
                match Verb::from_reference(reference) {
                    Some(Verb::FileMenu | Verb::SearchClipboard) => {
                        reference
                            .parameters
                            .insert("extra".into(), serde_json::json!(true));
                    }
                    Some(Verb::ClipToggle | Verb::TextMenu) => reference.action_version += 1,
                    _ => {}
                }
            }
        }
        for (query, expected) in [
            ("ea: wjcd", Verb::FileMenu),
            ("ea: jtb", Verb::ClipToggle),
            ("ea: ssjtb", Verb::SearchClipboard),
            ("ea: wbcd", Verb::TextMenu),
        ] {
            assert!(
                matches!(destinations(&index, query).as_slice(),
                [Destination::EaClipUnavailable { verb, .. }] if *verb == expected),
                "{query}"
            );
        }
        index.eaclip_shortcuts.missing_target();
        let blocked = destinations(&index, "ea:");
        assert!(!blocked.is_empty());
        assert!(blocked.iter().all(|item| {
            let Destination::EaClipUnavailable { verb, .. } = item else {
                return false;
            };
            !matches!(
                verb,
                Verb::FileMenu | Verb::ClipToggle | Verb::SearchClipboard | Verb::TextMenu
            ) || index
                .eaclip_shortcuts
                .recordable(&index.actions, item)
                .is_none()
        }));
        assert!(blocked
            .iter()
            .all(|item| matches!(item, Destination::EaClipUnavailable { .. })));
    }

    #[test]
    fn missing_browser_connector_explains_only_page_actions_until_the_target_changes() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 13)));
        let mut index = shortcut_index(&plugins, false);
        index
            .eaclip_shortcuts
            .available
            .retain(|verb| !verb.needs_page_connector());
        index.eaclip_shortcuts.needs_connector = true;
        for query in ["wysc", "ea:网页收藏", "ea:收藏网页链接"] {
            assert!(matches!(&destinations(&index, query)[0],
                Destination::EaClipUnavailable { reason, .. } if reason.contains("连接器")));
        }
        assert_eq!(scoped_verbs(&index, "ea:sqcd"), [Verb::Bookmarks]);
        index.eaclip_shortcuts.missing_target();
        assert!(matches!(&destinations(&index, "wysc")[0],
            Destination::EaClipUnavailable { reason, .. } if reason.contains("原窗口")));
    }

    #[test]
    fn eaclip_shortcuts_require_a_resolved_daily_action() {
        let mut plugins = Plugins::default();
        let disabled = shortcut_index(&plugins, false);
        plugins.simulate_eaclip_install(Err("未安装".into()));
        let missing = shortcut_index(&plugins, false);
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 8)));
        let test_profile = shortcut_index(&plugins, true);
        let mut wrong = shortcut_index(&plugins, false);
        wrong.eaclip_shortcuts = EaClipShortcuts::new(true, false, |_| Some(Verb::Reopen));
        let aliases = [
            "jtb", "wjcd", "dkjtb", "jtbcd", "ckcd", "xzsc", "fzsc", "wjsc", "sdscwz", "jhss",
            "wysc", "xzlj", "xjbj", "sssc", "dksc", "sqcd", "cklb", "ssjtb", "jtbss", "wbcd",
        ];
        for index in [&disabled, &test_profile] {
            assert_eq!(
                destinations(index, "剪贴板")[0],
                Destination::Page(Page::TextHistory)
            );
            for query in aliases {
                assert!(matches!(index.results(query), Results::ApplicationsLoading));
            }
        }
        for index in [&missing, &wrong] {
            assert!(matches!(
                destinations(index, "剪贴板").as_slice(),
                [
                    Destination::EaClipUnavailable {
                        verb: Verb::ClipToggle,
                        ..
                    },
                    Destination::Page(Page::TextHistory),
                    ..
                ]
            ));
            for query in aliases {
                assert!(matches!(destinations(index, query).as_slice(),
                    [Destination::EaClipUnavailable { reason, .. }] if reason.contains("扩展页")));
            }
        }
    }

    #[test]
    fn first_enable_protects_only_exact_direct_queries_before_settings_are_saved() {
        for (term, expected) in [
            (" WjCd ", Verb::FileMenu),
            (" JtBcD ", Verb::ClipboardMenu),
            ("CkCd", Verb::WindowMenu),
            ("WbCd", Verb::TextMenu),
            ("SsJtB", Verb::SearchClipboard),
            ("JtBsS", Verb::SearchClipboard),
            ("JtB", Verb::ClipToggle),
            ("DkJtB", Verb::ClipShow),
            ("XzSc", Verb::CollectSelection),
            ("JhSs", Verb::SearchToggle),
            ("WySc", Verb::SavePageLink),
            ("XzLj", Verb::SaveSelectedLink),
            ("XjBj", Verb::NewNote),
            ("SsSc", Verb::SearchFavorites),
            ("DkSc", Verb::OpenFavorites),
            ("SqCd", Verb::Bookmarks),
            ("CkLb", Verb::ReopenList),
        ] {
            let mut entry = package("examples.n10-rust", term.trim());
            entry.definition.id = "toggle".into();
            entry.definition.version = 1;
            let mut index = SearchIndex {
                actions: vec![SearchAction::from_package(&entry)],
                ..Default::default()
            };
            let disabled = destinations(&index, term);
            assert!(
                matches!(disabled.as_slice(), [Destination::RunAction { action, .. }]
                if matches!(action.as_ref(), ActionSpec::Invoke(_)))
            );
            let scoped = format!("动作：{}", term.trim());
            let partial = &term.trim()[..term.trim().len() - 1];
            let scoped_before = destinations(&index, &scoped);
            let partial_before = destinations(&index, partial);
            index.eaclip_shortcuts = EaClipShortcuts::new(false, true, |_| unreachable!());
            assert!(matches!(destinations(&index, term).as_slice(),
                [Destination::EaClipUnavailable { verb, reason },
                 Destination::RunAction { provider, .. }]
                if *verb == expected && reason.contains("准备") && provider.contains("旧动作包")));
            assert_eq!(destinations(&index, &scoped), scoped_before);
            assert_eq!(destinations(&index, partial), partial_before);
        }
    }

    #[test]
    fn unavailable_direct_queries_keep_namesakes_but_never_default_to_them() {
        let mut plugins = Plugins::default();
        plugins.simulate_eaclip_install(Ok(semver::Version::new(0, 34, 9)));
        let mut index = shortcut_index(&plugins, false);
        let mut original = shortcut_index(&plugins, true);
        for (query, verb) in [
            ("文件菜单", Verb::FileMenu),
            (" WjCd ", Verb::FileMenu),
            ("剪贴板菜单", Verb::ClipboardMenu),
            (" JtBcD ", Verb::ClipboardMenu),
            ("窗口菜单", Verb::WindowMenu),
            ("CkCd", Verb::WindowMenu),
            ("文本菜单", Verb::TextMenu),
            ("WbCd", Verb::TextMenu),
            ("搜索剪贴板", Verb::SearchClipboard),
            ("剪贴板搜索", Verb::SearchClipboard),
            ("搜索剪贴板历史", Verb::SearchClipboard),
            ("SsJtB", Verb::SearchClipboard),
            ("JtBsS", Verb::SearchClipboard),
            ("剪贴板", Verb::ClipToggle),
            ("剪贴板历史", Verb::ClipToggle),
            ("切换剪贴板历史", Verb::ClipToggle),
            ("JtB", Verb::ClipToggle),
            ("打开剪贴板", Verb::ClipShow),
            ("打开剪贴板历史", Verb::ClipShow),
            ("DkJtB", Verb::ClipShow),
            ("选中收藏", Verb::CollectSelection),
            ("只读文字收藏", Verb::CollectSelection),
            ("XzSc", Verb::CollectSelection),
            ("复制选区收藏", Verb::CollectCopy),
            ("FzSc", Verb::CollectCopy),
            ("收藏选中文件", Verb::SaveSelectedFiles),
            ("WjSc", Verb::SaveSelectedFiles),
            ("手动收藏网址", Verb::SaveTypedLink),
            ("SdScWz", Verb::SaveTypedLink),
            ("聚合搜索", Verb::SearchToggle),
            ("切换聚合搜索", Verb::SearchToggle),
            ("JhSs", Verb::SearchToggle),
            ("收藏网页链接", Verb::SavePageLink),
            ("WySc", Verb::SavePageLink),
            ("收藏选中网址", Verb::SaveSelectedLink),
            ("XzLj", Verb::SaveSelectedLink),
            ("新建笔记", Verb::NewNote),
            ("XjBj", Verb::NewNote),
            ("搜索收藏", Verb::SearchFavorites),
            ("SsSc", Verb::SearchFavorites),
            ("打开收藏", Verb::OpenFavorites),
            ("DkSc", Verb::OpenFavorites),
            ("书签菜单", Verb::Bookmarks),
            ("SqCd", Verb::Bookmarks),
            ("重开列表", Verb::ReopenList),
            ("CkLb", Verb::ReopenList),
        ] {
            for catalog in [&mut index, &mut original] {
                catalog
                    .actions
                    .insert(0, SearchAction::from_package(&package("legacy", query)));
            }
            let mut loading = shortcut_index(&plugins, false);
            loading.eaclip_shortcuts =
                EaClipShortcuts::new(true, true, |_| panic!("更新中不应解析动作"));
            assert!(matches!(&destinations(&loading, query)[0],
                Destination::EaClipUnavailable { reason, .. } if reason.contains("准备")));
            index.eaclip_shortcuts.missing_target();
            let items = destinations(&index, query);
            assert!(
                matches!(&items[0], Destination::EaClipUnavailable { verb: found, reason }
                if *found == verb && reason.contains("原窗口"))
            );
            assert!(items
                .iter()
                .any(|item| matches!(item, Destination::RunAction { action, .. }
                if matches!(action.as_ref(), ActionSpec::Invoke(_)))));
            assert!(!items
                .iter()
                .any(|item| matches!(item, Destination::RunAction { action, .. }
                if **action == ActionSpec::Plugin(PluginActionRef::eaclip(verb)))));
            let before = destinations(&index, "");
            index.recent.destinations.record(&items[0]);
            assert_eq!(destinations(&index, ""), before);
        }
        for query in [
            "文件",
            "wjc",
            "jtbx",
            "动作：文件菜单",
            "剪贴板:",
            "应用: jtb",
            "动作：jhss",
        ] {
            assert!(index.results(query) == original.results(query), "{query}");
        }
    }

    #[test]
    fn note_shortcuts_require_the_exact_manifest_reference_and_individual_availability() {
        let mut index = shortcut_index(&Plugins::default(), false);
        index.eaclip_shortcuts = EaClipShortcuts::new(true, false, |reference| {
            Verb::from_reference(reference).filter(|verb| *verb != Verb::SearchFavorites)
        });
        let find = |query| index.eaclip_shortcuts.find(&index.actions, query);
        assert!(find("xjbj").is_some() && find("dksc").is_some());
        for query in ["sssc", "搜索收藏", "云笔记", "笔记", "收藏"] {
            assert!(find(query).is_none());
        }
        for entry in &mut index.actions {
            if let ActionSpec::Plugin(reference) = &mut entry.action {
                match Verb::from_reference(reference) {
                    Some(Verb::NewNote) => reference.action_version += 1,
                    Some(Verb::OpenFavorites) => {
                        reference
                            .parameters
                            .insert("extra".into(), serde_json::json!(true));
                    }
                    _ => {}
                }
            }
        }
        for query in ["xjbj", "新建笔记", "dksc", "打开收藏"] {
            assert!(index.eaclip_shortcuts.find(&index.actions, query).is_none());
        }
    }

    #[test]
    fn blank_queries_find_only_the_foreground_blank_action() {
        use crate::wheel_workspace::chrome_links::{BLANK, INCOGNITO, LINKS};
        let actions = LINKS
            .into_iter()
            .chain([INCOGNITO, BLANK])
            .map(SearchAction::from_chrome_page)
            .collect::<Vec<_>>();
        for query in ["Chrome 空白页", "新建空白页", "about:blank", "open_blank"] {
            let results = matching_actions(&actions, query);
            assert!(
                matches!(results.as_slice(), [Destination::RunAction { action, provider, .. }]
                if provider == "Chrome" && action.as_ref() == &BLANK.action())
            );
        }
        assert!(matching_actions(&actions, "新标签页").is_empty());
    }

    #[test]
    fn incognito_opens_the_native_action_without_hiding_a_same_named_package() {
        use crate::wheel_workspace::chrome_links::{INCOGNITO, LINKS};
        let mut actions = Vec::from(LINKS.map(SearchAction::from_chrome_page));
        actions.push(SearchAction::from_chrome_page(INCOGNITO));
        for query in ["Chrome 无痕打开", "隐身窗口", "incognito"] {
            let matches = matching_actions(&actions, query);
            assert!(
                matches!(matches.as_slice(), [Destination::RunAction { action, provider, .. }]
                if provider == "Chrome" && action.as_ref() == &INCOGNITO.action())
            );
        }
        actions.push(SearchAction::from_package(&package(
            "browser.private",
            INCOGNITO.command.label(),
        )));
        let matches = matching_actions(&actions, INCOGNITO.command.label());
        assert_eq!(matches.len(), 2);
        assert!(matches.iter().any(|item| matches!(item,
            Destination::RunAction { action, .. } if matches!(action.as_ref(), ActionSpec::Invoke(_)))));
    }

    #[test]
    fn exact_match_runs_versioned_package_and_keeps_library_filter_separate() {
        let actions = [
            SearchAction::from_package(&package("text.convert", "转换 JSON")),
            SearchAction::from_package(&package("text.json", "JSON")),
        ];
        let exact = Destination::RunAction {
            title: "JSON".into(),
            provider: "工具包".into(),
            action: Box::new(ActionSpec::Invoke(ActionCall {
                package_id: "text.json".into(),
                action_id: "format-json".into(),
                action_version: 3,
                input: serde_json::json!({}),
            })),
        };
        for query in ["JSON", "工具包 text.json"] {
            assert_eq!(matching_actions(&actions, query).first(), Some(&exact));
        }
        assert!(matching_actions(&actions, "").is_empty());
        assert!(matching_actions(&actions, "无匹配内容").is_empty());

        let index = SearchIndex {
            actions: actions.into(),
            ..SearchIndex::default()
        };
        assert!(matches!(index.results("动作：工具包 text.JSON"),
            Results::Destinations(items) if items == [exact, Destination::ActionLibraryQuery("工具包 text.JSON".into())]));
    }

    #[test]
    fn incognito_search_runs_the_same_call_as_the_installed_action() {
        let mut manifest: omnitrigger_actions::PackageManifest = serde_json::from_str(
            include_str!("../../../../examples/actions/browser-incognito/action.json"),
        )
        .unwrap();
        let call: ActionCall = serde_json::from_str(include_str!(
            "../../../../examples/actions/browser-incognito/call.json"
        ))
        .unwrap();
        let entry = CatalogAction {
            package_id: manifest.id,
            package_name: manifest.name,
            package_version: manifest.version,
            definition: manifest.actions.remove(0),
        };
        let index = SearchIndex {
            actions: vec![SearchAction::from_package(&entry)],
            ..Default::default()
        };
        for query in [
            "无痕",
            "动作: 无痕",
            "动作：浏览器无痕窗口 / 在无痕窗口打开当前标签页",
        ] {
            let Results::Destinations(items) = index.results(query) else {
                panic!("{query}")
            };
            let Destination::RunAction { action, .. } = &items[0] else {
                panic!("{items:?}")
            };
            assert_eq!(action.as_ref(), &ActionSpec::Invoke(call.clone()));
        }
    }

    #[test]
    fn plugin_parameters_and_same_named_packages_keep_their_own_identity() {
        let mut reference = crate::plugins::PluginActionRef::inspector();
        reference
            .parameters
            .insert("mode".into(), serde_json::json!("selection"));
        let plugin = PluginCatalogAction {
            reference: reference.clone(),
            plugin_name: "工具包".into(),
            title: "格式化".into(),
            description: "插件关键词".into(),
        };
        let actions = [
            SearchAction::from_package(&package("one", "格式化")),
            SearchAction::from_package(&package("two", "格式化")),
            SearchAction::from_plugin(&plugin),
        ];
        let matches = matching_actions(&actions, "格式化");
        assert_eq!(matches.len(), 3);
        assert!(
            matches!(&matches[0], Destination::RunAction { provider, .. } if provider.contains("one / format-json"))
        );
        assert!(
            matches!(&matches[1], Destination::RunAction { provider, .. } if provider.contains("two / format-json"))
        );
        assert!(
            matches!(matching_actions(&actions, "插件关键词").as_slice(),
            [Destination::RunAction { action, .. }] if action.as_ref() == &ActionSpec::Plugin(reference))
        );
    }
}
