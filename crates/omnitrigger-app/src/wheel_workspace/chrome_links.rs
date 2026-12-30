//! Chrome 专用布局的当前网页操作。只有 LINKS 中的动作参与复制链接的替换匹配。
use super::WheelScope;
use crate::{
    browser_actions::{BrowserAction, BrowserCommand},
    eaclip::Verb,
    scenes::CompiledScenes,
    ActionSpec, Context, Workspace,
};
use omnitrigger_core::WindowRole;

pub(super) const PAGE_ONLY: &str = "此布局不适用，请在 Chrome 布局中配置当前网页操作。";
pub(super) const FILES_ONLY: &str = "请在 Windows 桌面或资源管理器中选中本机普通文件或文件夹。";
pub(crate) const SAVE_FILES_HINT: &str =
    "在 Windows 桌面或资源管理器选中本机普通文件或文件夹。在 Reflex 核对后保存到 EaClip，只收藏路径，不模拟复制。";
pub(crate) const BOOKMARK_HINT: &str =
    "书签菜单需要浏览器连接器和扩展的书签权限。多个配置在线时，请在 EaClip 选择“书签来源”。";
pub(crate) const SAVE_LINK_HINT: &str =
    "通过连接器读取 Chrome 普通网页。在 Reflex 核对标题、网址和收藏文件夹，点“保存链接”才写入 EaClip。";
pub(crate) const TYPED_LINK_HINT: &str =
    "手动输入 HTTP(S) 网址，确认后才保存到 EaClip。无需浏览器或选区，不自动读取剪贴板。";
pub(crate) const PAGE_TEXT_HINT: &str =
    "通过连接器将 Chrome 普通网页标题和网址交给 EaClip，作为文字草稿手动保存。";
pub(crate) const COLLECT_COPY_HINT: &str =
    "EaClip 发送 Ctrl+C，会改写剪贴板。按应用提供的格式生成草稿，需在 EaClip 确认保存。终端等应用不可用。";

pub(crate) fn eaclip_hint(verb: Verb) -> Option<&'static str> {
    match verb {
        Verb::ClipboardMenu => Some("在原窗口打开 EaClip 双栏剪贴板菜单，浏览历史并预览内容，不读取选区。"),
        Verb::WindowMenu => Some("从原窗口打开 EaClip 窗口菜单，选择要切换或管理的窗口，不读取选区。"),
        Verb::TextMenu => Some("从原窗口打开 EaClip 文本菜单，手动选择处理规则。打开菜单时不读取选区。"),
        Verb::SearchClipboard => Some("打开 EaClip 聚合搜索，只查找剪贴板历史。"),
        Verb::Bookmarks => Some(BOOKMARK_HINT),
        Verb::Reopen => Some("按 EaClip 偏好处理。点击式轮盘按住左 Ctrl 选中可直接显示重开列表。"),
        Verb::ReopenList => Some("显示最近关闭的文件夹列表，选择后再打开。"),
        Verb::CollectPage => Some(PAGE_TEXT_HINT),
        Verb::SavePageLink => Some(SAVE_LINK_HINT),
        Verb::SaveTypedLink => Some(TYPED_LINK_HINT),
        Verb::SaveSelectedLink => Some("只读原窗口中选中的一个 HTTP(S) 网址，核对后保存为 EaClip 链接。无需浏览器连接器，不复制。"),
        Verb::SaveSelectedFiles => Some(SAVE_FILES_HINT),
        Verb::CollectSelection => Some("只读取选中的文字，不改写剪贴板。在 EaClip 核对后保存。"),
        Verb::CollectCopy => Some(COLLECT_COPY_HINT),
        _ => verb.clipboard_hint(),
    }
}

pub(super) fn page_collection(verb: Verb) -> bool {
    verb.needs_page_connector()
}

pub(crate) fn needs_chrome_page(action: &ActionSpec) -> bool {
    match action {
        ActionSpec::Browser(browser) => browser.command.needs_target(),
        ActionSpec::Plugin(reference) => {
            Verb::from_wheel_action(reference).is_some_and(page_collection)
        }
        _ => false,
    }
}

pub(crate) fn uses_connector(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Browser(_))
        || matches!(action, ActionSpec::Plugin(reference)
            if Verb::from_wheel_action(reference).is_some_and(|verb| page_collection(verb) || verb == Verb::Bookmarks))
}

pub(super) fn is_other_app(process: &str) -> bool {
    !process.eq_ignore_ascii_case("chrome.exe")
}

pub(super) fn needs_file_selection(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Plugin(reference)
        if Verb::from_wheel_action(reference) == Some(Verb::SaveSelectedFiles))
}

// explorer.exe 还承载任务栏。已指定应用时，场景也必须允许该布局对应的窗口角色。
pub(super) fn file_layout(process: Option<&str>, role: WindowRole) -> bool {
    let name = match role {
        WindowRole::Application => "explorer.exe",
        WindowRole::Desktop => "@desktop",
        _ => return false,
    };
    process.is_none_or(|process| process.eq_ignore_ascii_case(name))
}

pub(crate) fn files_mismatch(
    process: Option<&str>,
    scene: Option<(&CompiledScenes, &str)>,
) -> Option<&'static str> {
    let scope =
        scene.and_then(|(scenes, name)| crate::wheel_scenes::scene_scope(scenes, name).ok());
    let allowed = [WindowRole::Desktop, WindowRole::Application]
        .into_iter()
        .any(|role| {
            file_layout(process, role)
                && scope
                    .as_ref()
                    .is_none_or(|rule| rule.matches(Some("explorer.exe"), role))
        });
    (!allowed).then_some(FILES_ONLY)
}

pub(super) fn layout_mismatch(process: Option<&str>, action: &ActionSpec) -> Option<&'static str> {
    if needs_file_selection(action) {
        return files_mismatch(process, None);
    }
    (process.is_some_and(is_other_app) && needs_chrome_page(action)).then_some(PAGE_ONLY)
}

pub(super) fn scene_excludes_chrome(scenes: &CompiledScenes, name: &str) -> bool {
    crate::wheel_scenes::scene_scope(scenes, name).is_ok_and(|scope| {
        !scope.matches(
            Some("chrome.exe"),
            omnitrigger_core::WindowRole::Application,
        )
    })
}

// 通用布局和允许多个应用的场景可以放置网页操作，运行时再看实际的前台窗口。
pub(super) fn scope_mismatch(
    scope: Option<&WheelScope>,
    scenes: &CompiledScenes,
    action: &ActionSpec,
) -> Option<&'static str> {
    let scope = scope?;
    if needs_file_selection(action) {
        return files_mismatch(scope.process(), scope.scene().map(|name| (scenes, name)));
    }
    layout_mismatch(scope.process(), action).or_else(|| {
        let name = scope.scene()?;
        (needs_chrome_page(action) && scene_excludes_chrome(scenes, name)).then_some(PAGE_ONLY)
    })
}

pub(crate) struct PageChoice {
    pub label: &'static str,
    pub aliases: &'static [&'static str],
    pub command: BrowserCommand,
}

pub(crate) const LINKS: [PageChoice; 3] = [
    PageChoice {
        label: "复制网址",
        aliases: &["获取网址"],
        command: BrowserCommand::CopyUrl,
    },
    PageChoice {
        label: "MD 链接",
        aliases: &["超链接md", "Markdown 链接", "复制 Markdown 链接"],
        command: BrowserCommand::CopyMarkdown,
    },
    PageChoice {
        label: "两行链接",
        aliases: &["超链接两行", "标题和网址", "复制标题和网址"],
        command: BrowserCommand::CopyTitleUrl,
    },
];

pub(crate) const BLANK: PageChoice = PageChoice {
    label: "空白页",
    aliases: &["打开空白页", "新建空白页", "about:blank", "open_blank"],
    command: BrowserCommand::OpenBlank,
};

pub(crate) const INCOGNITO: PageChoice = PageChoice {
    label: "无痕打开",
    aliases: &[
        "在无痕窗口打开当前标签页",
        "隐身窗口",
        "隐身打开",
        "open_incognito",
    ],
    command: BrowserCommand::OpenIncognito,
};

impl PageChoice {
    pub fn keywords(&self) -> String {
        format!(
            "Chrome 浏览器 {} {} {}",
            self.command.label(),
            self.label,
            self.aliases.join(" ")
        )
    }

    pub fn action(&self) -> ActionSpec {
        ActionSpec::Browser(BrowserAction {
            command: self.command.clone(),
            profile: None,
        })
    }

    pub fn matches(&self, label: &str) -> bool {
        std::iter::once(&self.label)
            .chain(self.aliases)
            .any(|name| name.eq_ignore_ascii_case(label.trim()))
    }
}

pub(super) fn is_blank(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Browser(browser)
        if browser.profile.is_none() && browser.command == BLANK.command)
}

pub(super) fn is_link(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Browser(browser)
        if browser.profile.is_none() && LINKS.iter().any(|link| link.command == browser.command))
}

impl WheelScope {
    pub(crate) fn is_chrome(&self) -> bool {
        self.process().is_some_and(|name| !is_other_app(name))
    }
}

impl Workspace {
    pub(crate) fn wheel_page_mismatch(&self, action: &ActionSpec) -> Option<&'static str> {
        scope_mismatch(self.wheel_scope.as_ref(), &self.wheel_scenes, action)
    }

    pub(crate) fn wheel_editor_unavailable(&self, action: &ActionSpec) -> Option<String> {
        self.wheel_page_mismatch(action)
            .map(String::from)
            .or_else(|| self.action_unavailable_reason(action))
    }

    pub(crate) fn put_chrome_page(&mut self, choice: &PageChoice, cx: &mut Context<Self>) {
        if self.recording
            || self.wheels_error.is_some()
            || !self.wheel_scope.as_ref().is_some_and(WheelScope::is_chrome)
        {
            return;
        }
        let action = choice.action();
        if let Some(reason) = self.wheel_page_mismatch(&action) {
            self.error = Some(reason.into());
            cx.notify();
            return;
        }
        self.put_wheel_action(choice.label.into(), action, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::PluginActionRef;

    #[test]
    fn eaclip_menus_are_available_across_layouts_without_a_connector_or_selection() {
        for verb in [Verb::ClipboardMenu, Verb::WindowMenu, Verb::TextMenu] {
            let reference = PluginActionRef::eaclip(verb);
            assert_eq!(Verb::from_wheel_action(&reference), Some(verb));
            assert!(verb.needs_target());
            let action = ActionSpec::Plugin(reference);
            assert!(!uses_connector(&action));
            assert!(!needs_chrome_page(&action));
            assert!(!needs_file_selection(&action));
            let hint = eaclip_hint(verb).unwrap();
            assert!(hint.contains("原窗口") && hint.contains("不读取选区"));
            for scope in [
                None,
                Some(WheelScope::App("@desktop".into())),
                Some(WheelScope::App("code.exe".into())),
                Some(WheelScope::App("chrome.exe".into())),
            ] {
                assert_eq!(
                    scope_mismatch(scope.as_ref(), &CompiledScenes::default(), &action),
                    None
                );
            }
        }
    }

    #[test]
    fn typed_links_are_explicit_choices_without_a_browser_or_file_selection() {
        let verb = Verb::SaveTypedLink;
        let reference = PluginActionRef::eaclip(verb);
        assert_eq!(Verb::from_wheel_action(&reference), Some(verb));
        assert!(!verb.needs_target());
        assert_eq!(eaclip_hint(verb), Some(TYPED_LINK_HINT));
        let action = ActionSpec::Plugin(reference);
        assert!(!uses_connector(&action) && !needs_file_selection(&action));
        let scenes = CompiledScenes::default();
        for scope in [
            None,
            Some(WheelScope::App("@desktop".into())),
            Some(WheelScope::App("omnitrigger.exe".into())),
            Some(WheelScope::App("chrome.exe".into())),
        ] {
            assert_eq!(scope_mismatch(scope.as_ref(), &scenes, &action), None);
        }
    }

    #[test]
    fn file_favorites_require_a_shell_layout_and_an_appropriate_foreground_scene() {
        let action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SaveSelectedFiles));
        assert!(needs_file_selection(&action));
        assert!(!uses_connector(&action) && !needs_chrome_page(&action));
        let scenes = crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "desktop": {"process_scope":{"identity":"shell_context","allow":["desktop"]}},
                "taskbar": {"process_scope":{"identity":"shell_context","allow":["taskbar"]}},
                "other": {"process_scope":{"deny":["explorer.exe"]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap();
        for layout in [None, Some("EXPLORER.exe"), Some("@desktop")] {
            assert_eq!(layout_mismatch(layout, &action), None);
        }
        for layout in ["explorer", "chrome.exe", "@taskbar", "code.exe"] {
            assert_eq!(layout_mismatch(Some(layout), &action), Some(FILES_ONLY));
        }
        for (scope, allowed) in [
            (WheelScope::Scene("desktop".into()), true),
            (WheelScope::Scene("taskbar".into()), false),
            (WheelScope::Scene("other".into()), false),
            (
                WheelScope::AppScene {
                    process: "@desktop".into(),
                    name: "desktop".into(),
                },
                true,
            ),
            (
                WheelScope::AppScene {
                    process: "explorer.exe".into(),
                    name: "desktop".into(),
                },
                false,
            ),
        ] {
            assert_eq!(
                scope_mismatch(Some(&scope), &scenes, &action),
                (!allowed).then_some(FILES_ONLY)
            );
        }
    }

    #[test]
    fn connector_and_foreground_page_are_distinct_requirements() {
        let plugin = |verb| ActionSpec::Plugin(PluginActionRef::eaclip(verb));
        for action in LINKS
            .iter()
            .chain([&INCOGNITO, &BLANK])
            .map(PageChoice::action)
            .chain([plugin(Verb::CollectPage), plugin(Verb::SavePageLink)])
        {
            assert!(uses_connector(&action) && needs_chrome_page(&action));
            assert_eq!(layout_mismatch(None, &action), None);
            assert_eq!(layout_mismatch(Some("CHROME.exe"), &action), None);
            for process in ["@desktop", "msedge.exe", "code.exe", "chrome"] {
                assert_eq!(layout_mismatch(Some(process), &action), Some(PAGE_ONLY));
            }
        }
        let new_tab = ActionSpec::Browser(BrowserAction {
            command: BrowserCommand::NewTab { url: None },
            profile: None,
        });
        for action in [plugin(Verb::Bookmarks), new_tab] {
            assert!(uses_connector(&action));
            assert!(!needs_chrome_page(&action));
            assert_eq!(layout_mismatch(Some("code.exe"), &action), None);
        }
        for verb in [
            Verb::CollectSelection,
            Verb::CollectCopy,
            Verb::FileMenu,
            Verb::SearchFavorites,
            Verb::SearchClipboard,
        ] {
            assert!(!uses_connector(&plugin(verb)) && !needs_chrome_page(&plugin(verb)));
        }
    }

    #[test]
    fn named_scenes_use_their_foreground_rule_and_not_their_display_name() {
        let scenes = crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "chrome": {"process_scope":{"deny":["CHROME"]}},
                "office": {"process_scope":{"allow":["code.exe","chrome"]}},
                "desktop": {"process_scope":{"identity":"shell_context","allow":["desktop"]}},
                "pointer": {"pointer_scope":{"allow":["code.exe"]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap();
        for (name, denied) in [
            ("chrome", true),
            ("office", false),
            ("desktop", true),
            ("pointer", false),
            ("missing", false),
        ] {
            let scope = WheelScope::Scene(name.into());
            assert_eq!(
                scope_mismatch(Some(&scope), &scenes, &INCOGNITO.action()).is_some(),
                denied,
                "{name}"
            );
            let bookmark = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::Bookmarks));
            assert_eq!(scope_mismatch(Some(&scope), &scenes, &bookmark), None);
        }
    }

    #[test]
    fn application_scene_page_actions_require_both_the_chrome_layout_and_a_matching_scene() {
        let scenes = crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "work": {"process_scope":{"allow":["chrome", "code"]}},
                "other": {"process_scope":{"deny":["chrome.exe"]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap();
        for (process, name, chrome, allowed) in [
            ("Chrome.EXE", "work", true, true),
            ("chrome.exe", "other", true, false),
            ("code.exe", "work", false, false),
            ("@desktop", "other", false, false),
        ] {
            let scope = WheelScope::AppScene {
                process: process.into(),
                name: name.into(),
            };
            assert_eq!(scope.is_chrome(), chrome);
            for action in [
                LINKS[0].action(),
                BLANK.action(),
                INCOGNITO.action(),
                ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage)),
                ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SavePageLink)),
            ] {
                assert_eq!(
                    scope_mismatch(Some(&scope), &scenes, &action),
                    (!allowed).then_some(PAGE_ONLY)
                );
            }
            let bookmarks = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::Bookmarks));
            assert_eq!(scope_mismatch(Some(&scope), &scenes, &bookmarks), None);
        }
    }

    #[test]
    fn only_chrome_layouts_offer_the_three_distinct_page_formats() {
        for process in ["Chrome.EXE", "chrome.exe"] {
            assert!(WheelScope::App(process.into()).is_chrome());
        }
        assert!(!WheelScope::App("chrome".into()).is_chrome());
        assert!(!WheelScope::App("msedge.exe".into()).is_chrome());
        assert!(!WheelScope::Scene("Chrome".into()).is_chrome());
        for (index, alias) in ["获取网址", "超链接MD", "超链接两行"].iter().enumerate()
        {
            let item = &LINKS[index];
            assert!(item.matches(alias));
            assert!(item.matches(item.label));
            assert!(!item.matches("复制标签页"));
            assert_eq!(LINKS.iter().filter(|link| link.matches(alias)).count(), 1);
            let action = item.action();
            assert!(is_link(&action));
            let ActionSpec::Browser(mut browser) = action else {
                unreachable!()
            };
            browser.validate().unwrap();
            browser.profile = Some("other".into());
            assert!(!is_link(&ActionSpec::Browser(browser)));
        }
    }

    #[test]
    fn blank_is_distinct_from_normal_tabs_and_clipboard_actions() {
        let action = BLANK.action();
        assert!(is_blank(&action));
        assert!(!is_link(&action));
        for name in ["空白页", "打开空白页", " about:blank "] {
            assert!(BLANK.matches(name));
        }
        for name in ["新标签页", "空白页搜索", "新建标签页", INCOGNITO.label] {
            assert!(!BLANK.matches(name));
        }
        for command in [
            BrowserCommand::NewTab { url: None },
            BrowserCommand::NewTab {
                url: Some("about:blank".into()),
            },
            INCOGNITO.command,
        ] {
            assert!(!is_blank(&ActionSpec::Browser(BrowserAction {
                command,
                profile: None
            })));
        }
        assert!(!is_blank(&ActionSpec::Browser(BrowserAction {
            command: BLANK.command,
            profile: Some("work".into())
        })));
    }

    #[test]
    fn incognito_is_a_separate_page_action_and_never_a_copy_candidate() {
        let action = INCOGNITO.action();
        assert!(!is_link(&action));
        assert!(!LINKS.iter().any(|link| link.matches(INCOGNITO.label)));
        assert!(matches!(
            action,
            ActionSpec::Browser(BrowserAction {
                command: BrowserCommand::OpenIncognito,
                profile: None,
            })
        ));
    }
}
