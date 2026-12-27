//! Chrome 专用布局的当前网页操作。只有 LINKS 中的动作参与复制链接的替换匹配。
use super::WheelScope;
use crate::{
    browser_actions::{BrowserAction, BrowserCommand},
    ActionSpec, Context, Workspace,
};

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

pub(super) fn is_link(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Browser(browser)
        if browser.profile.is_none() && LINKS.iter().any(|link| link.command == browser.command))
}

impl WheelScope {
    pub(crate) fn is_chrome(&self) -> bool {
        matches!(self, Self::App(name) if name.eq_ignore_ascii_case("chrome.exe"))
    }
}

impl Workspace {
    pub(crate) fn put_chrome_page(&mut self, choice: &PageChoice, cx: &mut Context<Self>) {
        if self.recording
            || self.wheels_error.is_some()
            || !self.wheel_scope.as_ref().is_some_and(WheelScope::is_chrome)
        {
            return;
        }
        self.put_wheel_action(choice.label.into(), choice.action(), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
