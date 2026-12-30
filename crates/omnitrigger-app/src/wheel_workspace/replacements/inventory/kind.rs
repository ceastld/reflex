//! 清单按已保存的引用筛选，不探测安装状态，也不展开动作参数。
use super::super::external_provider;
use crate::{
    action_detail, eaclip, local_action::LocalStep, settings::ActionSpec,
    wheel_workspace::chrome_links,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    All,
    External,
    Command,
    Package,
    EaClip,
    Connector,
    Plugin,
    Local,
    Builtin,
}

pub(super) const FILTERS: [Kind; 9] = [
    Kind::All,
    Kind::External,
    Kind::Command,
    Kind::Package,
    Kind::EaClip,
    Kind::Connector,
    Kind::Plugin,
    Kind::Local,
    Kind::Builtin,
];

impl Kind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::External => "外部动作",
            Self::Command => "程序",
            Self::Package => "动作包",
            Self::EaClip => "EaClip",
            Self::Connector => "连接器",
            Self::Plugin => "其他插件",
            Self::Local => "本地步骤",
            Self::Builtin => "内置",
        }
    }

    // 连接器可与 EaClip 重叠。“全部”直接按格统计，不能累加各分类的格数。
    pub(super) fn matches(self, action: &ActionSpec) -> bool {
        match self {
            Self::All => true,
            Self::External => matches!(action, ActionSpec::External(_)),
            Self::Command => matches!(action, ActionSpec::Command(_)),
            Self::Package => matches!(action, ActionSpec::Invoke(_)),
            Self::EaClip => matches!(action, ActionSpec::Plugin(p) if p.plugin_id == eaclip::ID),
            Self::Connector => chrome_links::uses_connector(action),
            Self::Plugin => matches!(action, ActionSpec::Plugin(p) if p.plugin_id != eaclip::ID),
            Self::Local => matches!(action, ActionSpec::Local(_)),
            Self::Builtin => matches!(
                action,
                ActionSpec::Notification
                    | ActionSpec::ShowPanel
                    | ActionSpec::ShowSearch
                    | ActionSpec::EditWheel {}
                    | ActionSpec::ShowWheel(_)
                    | ActionSpec::SendShortcut(_)
                    | ActionSpec::Window(_)
                    | ActionSpec::AdjustSystem(_)
                    | ActionSpec::Selection(_)
            ),
        }
    }
}

// 仅从配置字符串提取文件名，不访问文件系统。非 Windows 平台也要识别反斜杠。
fn program_name(program: &str) -> Option<&str> {
    let path = match program.as_bytes() {
        [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic() => &program[3..],
        // 裸名中出现空白时无法排除解释器参数；多段 .com 也可能是域名。
        _ if program.chars().any(char::is_whitespace)
            || program.rsplit_once('.').is_some_and(|(stem, suffix)| {
                suffix.eq_ignore_ascii_case("com") && stem.contains('.')
            }) =>
        {
            return None
        }
        _ => program,
    };
    let is_program = |name: &str| {
        name.rsplit_once('.').is_some_and(|(stem, extension)| {
            !stem.is_empty()
                && ["exe", "com", "cmd", "bat"]
                    .iter()
                    .any(|ext| extension.eq_ignore_ascii_case(ext))
        })
    };
    let file = path.rsplit(['\\', '/']).next()?;
    if !is_program(file)
        || path.starts_with("//")
        || path.contains([':', '"', '?', '#', '&', '|', ';', '='])
        || path.contains(" -")
        || path.contains(" /")
        || path.chars().any(char::is_control)
        || !file
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '+' | '.' | '(' | ')'))
    {
        return None;
    }
    // 旧配置偶尔将命令行填入程序字段，末尾的另一个文件可能只是参数。
    let mut words = path.split_whitespace();
    words.next_back()?;
    (!words.any(is_program)).then_some(file)
}

pub(super) fn summary(action: &ActionSpec) -> String {
    let text = match action {
        ActionSpec::Command(command) => program_name(&command.program).map_or_else(
            || "运行程序或脚本".into(),
            |name| format!("运行程序 · {name}"),
        ),
        ActionSpec::External(external) => {
            // 来源名称允许自由填写，避免照抄误填的路径或地址。
            if external
                .provider
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '+'))
            {
                external_provider(external)
            } else if external.disabled_reason.is_some() {
                "外部动作 · 已停用".into()
            } else {
                "外部动作".into()
            }
        }
        ActionSpec::Local(local) => {
            let mut text = local.summary();
            if local.steps.iter().any(|step| {
                matches!(
                    step,
                    LocalStep::Open { .. }
                        | LocalStep::OpenUrls { .. }
                        | LocalStep::WebSearch { .. }
                )
            }) {
                text.push_str(" · 含打开目标或网页");
            }
            text
        }
        ActionSpec::Selection(selection) => selection.label().into(),
        ActionSpec::Invoke(_)
        | ActionSpec::Browser(_)
        | ActionSpec::Plugin(_)
        | ActionSpec::Notification
        | ActionSpec::ShowPanel
        | ActionSpec::ShowSearch
        | ActionSpec::EditWheel {}
        | ActionSpec::ShowWheel(_)
        | ActionSpec::SendShortcut(_)
        | ActionSpec::Window(_)
        | ActionSpec::AdjustSystem(_) => action_detail(action),
    };
    if text.chars().count() > 48 {
        format!("{}…", text.chars().take(47).collect::<String>())
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::{program_name, summary, Kind, FILTERS};
    use crate::{
        browser_actions::{BrowserAction, BrowserCommand},
        eaclip::Verb,
        execution::CommandAction,
        external_action::ExternalAction,
        local_action::{LocalAction, LocalStep},
        plugins::PluginActionRef,
        selection_actions::SelectionAction,
        settings::ActionSpec,
    };
    use omnitrigger_actions::ActionCall;

    fn check(action: ActionSpec, expected: &[Kind]) -> String {
        let matches: Vec<_> = FILTERS.into_iter().filter(|k| k.matches(&action)).collect();
        assert_eq!(matches, expected);
        let text = summary(&action);
        assert!(!text.is_empty() && text.chars().count() <= 48 && !text.contains("private"));
        text
    }

    #[test]
    fn editing_the_current_wheel_is_a_local_builtin() {
        assert_eq!(
            check(ActionSpec::EditWheel {}, &[Kind::All, Kind::Builtin]),
            "编辑当前轮盘布局"
        );
    }

    #[test]
    fn only_page_collection_and_bookmarks_overlap_with_the_connector() {
        use Kind::{All, Connector, EaClip, Plugin};
        for verb in [Verb::Bookmarks, Verb::CollectPage, Verb::SavePageLink] {
            let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            assert!(check(action, &[All, EaClip, Connector]).contains(verb.wheel_label()));
        }
        for verb in [
            Verb::CollectSelection,
            Verb::ClipToggle,
            Verb::SearchToggle,
            Verb::SearchClipboard,
            Verb::TextMenu,
            Verb::SaveSelectedLink,
            Verb::SaveTypedLink,
            Verb::SaveSelectedFiles,
        ] {
            let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            assert!(check(action, &[All, EaClip]).contains(verb.wheel_label()));
        }
        let mut other = PluginActionRef::eaclip(Verb::Bookmarks);
        other.plugin_id = "custom".into();
        other.parameters.insert("key".into(), "private".into());
        check(ActionSpec::Plugin(other), &[All, Plugin]);
        check(
            ActionSpec::Browser(BrowserAction {
                command: BrowserCommand::NewTab {
                    url: Some("https://private.example/".into()),
                },
                profile: Some("private".into()),
            }),
            &[All, Connector],
        );
    }

    #[test]
    fn history_labels_match_saved_actions_and_hide_nonstandard_parameters() {
        for (verb, label) in [
            (Verb::ClipToggle, "EaClip · 剪贴板历史"),
            (Verb::SearchToggle, "EaClip · 聚合搜索"),
        ] {
            let mut reference = PluginActionRef::eaclip(verb);
            assert_eq!(summary(&ActionSpec::Plugin(reference.clone())), label);
            reference.parameters.insert("line".into(), "private".into());
            let custom = ActionSpec::Plugin(reference);
            assert_eq!(
                check(custom, &[Kind::All, Kind::EaClip]),
                "EaClip · 插件动作"
            );
        }
    }

    #[test]
    fn programs_expose_only_a_recognizable_executable_name() {
        for (program, file) in [
            (r"C:\Program Files\工具\My Tool.EXE", "My Tool.EXE"),
            ("D:/tools/start.cmd", "start.cmd"),
            (r"\\server\share\go.bat", "go.bat"),
            ("edit.com", "edit.com"),
        ] {
            assert_eq!(program_name(program), Some(file));
        }
        for program in [
            "https://private.example/app.exe",
            "//private.example/app.exe",
            r"C:\private\app.exe --token=private",
            "cmd.exe /c private.bat",
            "powershell private.cmd",
            r"powershell .\private.cmd",
            "private.example.com",
            "run.exe private.cmd",
            "private.ps1",
            "private",
            "private.exe:stream",
        ] {
            assert_eq!(program_name(program), None);
        }
    }

    #[test]
    fn program_and_package_summaries_hide_arguments_paths_and_disabled_reasons() {
        let command = CommandAction {
            program: r"C:\private\runner.exe".into(),
            args: vec!["private".into()],
            working_directory: Some(r"C:\private".into()),
        };
        assert_eq!(
            check(
                ActionSpec::Command(command.clone()),
                &[Kind::All, Kind::Command]
            ),
            "运行程序 · runner.exe"
        );
        for provider in ["工具", "https://private.example"] {
            let action = ActionSpec::External(ExternalAction {
                provider: provider.into(),
                command: command.clone(),
                disabled_reason: Some("private".into()),
            });
            assert!(check(action, &[Kind::All, Kind::External]).contains("已停用"));
        }
        check(
            ActionSpec::Invoke(ActionCall {
                package_id: "example".into(),
                action_id: "run".into(),
                action_version: 1,
                input: serde_json::json!({"body":"private"}),
            }),
            &[Kind::All, Kind::Package],
        );
    }

    #[test]
    fn local_open_steps_are_marked_without_inferring_a_connector_or_displaying_text() {
        let url = "https://private.example/?q=%s";
        for step in [
            LocalStep::Open {
                target: r"C:\private".into(),
            },
            LocalStep::OpenUrls { text: url.into() },
            LocalStep::WebSearch {
                url: url.into(),
                query: "private".into(),
            },
            LocalStep::InputText {
                text: "private".into(),
            },
        ] {
            let opens = !matches!(step, LocalStep::InputText { .. });
            let action = ActionSpec::Local(LocalAction {
                version: 1,
                steps: vec![step],
            });
            assert_eq!(
                check(action, &[Kind::All, Kind::Local]).contains("打开"),
                opens
            );
        }
        check(
            ActionSpec::Selection(SelectionAction::SearchOrOpenFile { url: url.into() }),
            &[Kind::All, Kind::Builtin],
        );
    }
}
