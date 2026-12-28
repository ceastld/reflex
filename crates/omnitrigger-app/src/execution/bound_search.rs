//! 只识别旧版独立安装的聚合搜索绑定，不解析链接、不访问安装目录。
use super::CommandAction;
use crate::settings::{ActionSpec, Binding};
use semver::Version;
use std::path::{Component, Path, PathBuf, Prefix};

fn programs_path(path: &Path) -> Option<String> {
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_)))
    {
        return None;
    }
    let text = path.to_str()?.replace('\\', "/");
    let root = text.strip_suffix('/').unwrap_or(&text);
    if !root.rsplit('/').next()?.eq_ignore_ascii_case("Programs")
        || root.split('/').skip(1).any(|part| {
            part.is_empty()
                || part.ends_with([' ', '.'])
                || part.contains([':', '?', '*', '<', '>', '|', '"'])
                || part.chars().any(char::is_control)
        })
    {
        return None;
    }
    Some(root.to_owned())
}

pub(crate) fn local_programs() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs");
    programs_path(&dir)?;
    Some(dir)
}

impl CommandAction {
    pub(crate) fn bound_search_version(&self, programs: &Path) -> Option<Version> {
        if !self.is_default_eaclip_search() {
            return None;
        }
        let root = programs_path(programs)?;
        let name = Path::new(&self.program)
            .parent()?
            .file_name()?
            .to_str()?
            .to_ascii_lowercase();
        let version = Version::parse(name.strip_prefix("eaclip-")?.strip_suffix("-bound")?).ok()?;
        if !version.pre.is_empty() || !version.build.is_empty() {
            return None;
        }
        let dir = format!("{root}/OmniTriggerClipboard/EaClip-{version}-bound");
        let host = self.args.windows(2).find(|pair| pair[0] == "--host")?;
        // components() 会忽略中间的点和多余分隔符。这里仅折叠大小写与 Windows 分隔符。
        let matches =
            |value: &str, expected: &str| value.replace('\\', "/").eq_ignore_ascii_case(expected);
        if !matches(&self.program, &format!("{dir}/eaclip-cli.exe"))
            || !matches(&host[1], &format!("{dir}/cliphost-gpui.exe"))
            || self
                .working_directory
                .as_deref()
                .is_some_and(|wd| !matches(wd.strip_suffix(['/', '\\']).unwrap_or(wd), &dir))
        {
            return None;
        }
        Some(version)
    }
}

pub(crate) fn bound_search_count(bindings: &[Binding], programs: Option<&Path>) -> usize {
    let Some(programs) = programs else { return 0 };
    bindings
        .iter()
        .filter(|binding| {
            binding.enabled
                && matches!(&binding.action,
            ActionSpec::Command(command) if command.bound_search_version(programs).is_some())
        })
        .count()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    const ROOT: &str = "D:/Synthetic User/Local/Programs";
    const DIR: &str = "D:/Synthetic User/Local/Programs/OmniTriggerClipboard/EaClip-0.34.9-bound";

    fn search(dir: &str) -> CommandAction {
        CommandAction {
            program: format!("{dir}/eaclip-cli.exe"),
            args: vec![
                "search-toggle".into(),
                "--host".into(),
                format!("{dir}/cliphost-gpui.exe"),
            ],
            working_directory: None,
        }
    }

    #[test]
    fn recognizes_only_the_paired_cli_with_optional_json_and_local_working_directory() {
        let root = Path::new(ROOT);
        let mut cmd = search(DIR);
        let expected = Some(Version::new(0, 34, 9));
        assert_eq!(cmd.bound_search_version(root), expected);
        cmd.program = cmd.program.to_ascii_lowercase().replace('/', "\\");
        cmd.working_directory = Some(format!("{}/", DIR.to_ascii_uppercase()));
        cmd.args.rotate_left(1);
        cmd.args.push("--json".into());
        assert_eq!(cmd.bound_search_version(root), expected);
        cmd.args.push("--json".into());
        assert_eq!(cmd.bound_search_version(root), None);
        for extra in ["--test-data-root", "--no-start", "--endpoint", "--profile"] {
            let mut cmd = search(DIR);
            cmd.args.extend([extra.to_owned(), "test".into()]);
            assert_eq!(cmd.bound_search_version(root), None);
        }
    }

    #[test]
    fn rejects_other_installs_version_variants_and_lexical_path_insertions() {
        let root = Path::new(ROOT);
        for other in [
            DIR.replace("Programs/", "Programs/other/"),
            DIR.replace("Programs/", "Programs/./"),
            DIR.replace("Programs/", "Programs//"),
            DIR.replace("Programs/", "Programs/staging/../"),
            DIR.replace("OmniTriggerClipboard", "Other"),
            DIR.replace("EaClip-", "EaClip-cli-"),
            DIR.replace("-bound", "-release"),
            DIR.replace("D:/", "E:/"),
        ] {
            assert_eq!(search(&other).bound_search_version(root), None, "{other}");
        }
        for version in [
            "0.34",
            "0.34.9.0",
            "00.34.9",
            "v0.34.9",
            "0.34.9-rc.1",
            "0.34.9+hotfix",
        ] {
            let cmd = search(&DIR.replace("0.34.9", version));
            assert_eq!(cmd.bound_search_version(root), None, "{version}");
        }
        for wd in [format!("{DIR}/."), format!("{DIR}/test"), ROOT.to_owned()] {
            let mut cmd = search(DIR);
            cmd.working_directory = Some(wd);
            assert!(cmd.is_default_eaclip_search());
            assert_eq!(cmd.bound_search_version(root), None);
        }
        let mut cmd = search(DIR);
        cmd.args[2] = format!("{DIR}/./cliphost-gpui.exe");
        assert!(cmd.is_default_eaclip_search());
        assert_eq!(cmd.bound_search_version(root), None);
        cmd.args[2] = format!("{DIR}/different.exe");
        assert_eq!(cmd.bound_search_version(root), None);
    }

    #[test]
    fn even_matching_untrusted_roots_must_be_plain_local_programs_paths() {
        for root in [
            "Programs",
            "D:/x/../Programs",
            "D:/Programs.bak",
            r"\\host\shared\Programs",
            r"\\?\D:\Programs",
        ] {
            let cmd = search(&DIR.replace(ROOT, root));
            assert_eq!(cmd.bound_search_version(Path::new(root)), None);
        }
    }

    #[test]
    fn diagnostics_only_count_enabled_standalone_commands_regardless_of_trigger() {
        let mut bindings = crate::settings::defaults();
        bindings[0].action = ActionSpec::Command(search(DIR));
        bindings[1].action = ActionSpec::Command(search(&DIR.replace("0.34.9", "1.4.123")));
        bindings[2].action = ActionSpec::Command(search(DIR));
        bindings[2].enabled = false;
        bindings[3].action = ActionSpec::Command(search("D:/Elsewhere"));
        bindings[4].action = ActionSpec::External(crate::external_action::ExternalAction {
            provider: "Synthetic".into(),
            command: search(DIR),
            disabled_reason: None,
        });
        assert_eq!(bound_search_count(&bindings, Some(Path::new(ROOT))), 2);
        assert_eq!(bound_search_count(&bindings, None), 0);
    }
}
