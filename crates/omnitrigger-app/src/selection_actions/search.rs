//! 搜索前先检查完整选区。疑似路径一旦被拒绝，就不再作为搜索词处理。
use crate::local_action::{encode_search_query, validate_text};
use omnitrigger_windows::{stat_local_path, validate_open_target, LocalPathKind};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Destination {
    File(String),
    Web(String),
}

pub(crate) fn validate_template(template: &str) -> Result<(), String> {
    const INVALID: &str = "请使用不含账号密码的 HTTP(S) 搜索地址，仅在路径或查询中放一个 %s。";
    if template.encode_utf16().take(2049).count() > 2048 {
        return Err("搜索地址模板不能超过 2048 个 UTF-16 单元。".into());
    }
    validate_open_target(template)?;
    let (_, rest) = template.split_once("://").ok_or(INVALID)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let url = url::Url::parse(template).map_err(|_| INVALID)?;
    // 检查原文中的主机边界，不能让解析器先消去多余斜杠、空用户名等内容。
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || authority.is_empty()
        || authority.contains(['@', '%'])
        || template.matches("%s").count() != 1
        || !template
            .split('#')
            .next()
            .unwrap_or_default()
            .contains("%s")
    {
        return Err(INVALID.into());
    }
    Ok(())
}

fn document(path: &str) -> bool {
    // 只提交已知数据文件，避免把可执行文件、脚本、快捷方式等交给系统关联执行。
    const TYPES: &[&str] = &[
        "txt", "md", "markdown", "rst", "log", "csv", "tsv", "json", "jsonl", "toml", "yaml",
        "yml", "xml", "ini", "cfg", "conf", "rs", "c", "h", "cpp", "cc", "hpp", "cs", "go", "java",
        "kt", "swift", "css", "pdf", "rtf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "jpg",
        "jpeg", "png", "gif", "bmp", "webp", "tif", "tiff", "heic", "avif", "mp3", "wav", "m4a",
        "flac", "ogg", "mp4", "webm", "mkv", "mov", "avi",
    ];
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| TYPES.iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
}

fn starts_command(text: &str) -> bool {
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:cmd|powershell|pwsh|wscript|cscript|mshta|rundll32)(?:\.exe)?\s")
            .unwrap()
    });
    COMMAND.is_match(text)
}

fn looks_local(text: &str) -> bool {
    // 盘符可能紧贴中文。先对整段文字检查，不能因另一处有网址而漏掉路径。
    static LOCAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)
              \\ | [a-z] : / (?: [^/] | $ )
            | (?: ^ | [^a-z0-9_] ) (?: [a-z] : (?: \S | $ ) | file: | \$(?:env:|\{|home\b) )
            | %[a-z_][a-z0-9_().-]* \x20 [a-z0-9_().\x20-]*%
            | (?: ^ | [^a-z0-9_] ) (?: \.{1,2}/ | ~/ )
            | \. (?:exe|bat|cmd|ps1|vbs|hta|msi|scr|lnk|url) (?: \s | $ )",
        )
        .unwrap()
    });
    // 仅明确的 HTTP(S) 网址可包含 :// 及多段路径。不能把任意冒号当成网址前缀。
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)
              (?: ^ | [^\p{L}\p{N}_] ) / \S
            | [^/:]+ / [^/:]+ /
            | [^/:]+ / [^/:]* \. [a-z0-9]+ \b
            | %[a-z_][a-z0-9_().-]*%",
        )
        .unwrap()
    });
    let candidate = text.trim_matches(['"', '\'', '“', '”', '‘', '’', '\x60']);
    matches!(candidate, "." | ".." | "~" | "/")
        || starts_command(candidate)
        || LOCAL.is_match(candidate)
        || candidate
            .split(|c: char| c.is_whitespace() || "，。；、：！？（）【】「」《》“”‘’".contains(c))
            .any(|part| {
                if !PATH.is_match(part) {
                    return false;
                }
                let Some((scheme, rest)) = part.split_once("://") else {
                    return true;
                };
                !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                    || rest.starts_with('/')
                    || rest.contains("://")
                    || !matches!(url::Url::parse(part), Ok(url) if url.has_host())
            })
}

pub(super) fn resolve(text: &str, template: &str) -> Result<Destination, String> {
    resolve_with(text, template, false, inspect_local)
}

pub(super) fn resolve_prefix(text: &str, template: &str) -> Result<Destination, String> {
    resolve_with(text, template, true, inspect_local)
}

fn inspect_local(path: &str) -> Option<LocalPathKind> {
    stat_local_path(path, || Ok(())).ok()
}

/// 从原文计数，遇到跨越边界的代理对时整个字符留在后半段。
fn split_prefix(text: &str) -> (&str, &str) {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > 128 {
            return text.split_at(index);
        }
    }
    (text, "")
}

fn resolve_with(
    text: &str,
    template: &str,
    prefix: bool,
    inspect: impl FnOnce(&str) -> Option<LocalPathKind>,
) -> Result<Destination, String> {
    const LOCAL: &str = "选区包含路径或命令，请单独选择一个本地文件的完整路径或只选搜索词。";
    validate_template(template)?;
    validate_text(text)?;
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        // 不去引号、不裁剪、不对路径解码。平台层逐级检查固定卷、链接及云端占位属性。
        validate_open_target(text)?;
        if !document(text) {
            return Err("只支持常见文档、开发源码与数据文件、图片和影音，未搜索此路径。".into());
        }
        return match inspect(text) {
            Some(LocalPathKind::File) => Ok(Destination::File(text.to_owned())),
            Some(LocalPathKind::Directory) => Err("选中的是目录，请只选择一个普通文件。".into()),
            Some(LocalPathKind::Missing) => Err("找不到选中的文件，未搜索此路径。".into()),
            _ => Err("无法确认是本地普通文件，未打开或搜索此路径。".into()),
        };
    }
    let full = text.trim();
    if looks_local(full) {
        return Err(LOCAL.into());
    }
    let query = if prefix {
        if text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
        {
            return Err("选区包含控制字符，请重新选择搜索词。".into());
        }
        let (head, tail) = split_prefix(text);
        let head = head.trim();
        // 前缀可能恰好截出可执行扩展名。后半段的句点等标点不单独视作路径。
        if (!tail.is_empty() && looks_local(head))
            || tail
                .split(['\r', '\n'])
                .any(|line| starts_command(line.trim_start()))
        {
            return Err(LOCAL.into());
        }
        head
    } else {
        full
    };
    if query.is_empty() {
        return Err("请先选中搜索词或一个本地文件的完整路径。".into());
    }
    if query.chars().take(2049).count() > 2048 {
        return Err("搜索词不能超过 2048 个字符，请缩小选区。".into());
    }
    let url = template.replacen("%s", &encode_search_query(query), 1);
    validate_open_target(&url)?;
    Ok(Destination::Web(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE: &str = "https://example.test/search?q=%s";

    #[test]
    fn prefix_counts_original_utf16_units_before_trimming_and_keeps_pairs_whole() {
        for (text, expected) in [
            (format!("  {}尾", "中".repeat(126)), "中".repeat(126)),
            (format!("{}😀尾", "a".repeat(127)), "a".repeat(127)),
            (format!("{}尾", "😀".repeat(64)), "😀".repeat(64)),
            ("字".repeat(4096), "字".repeat(128)),
            (format!("{}.", "字".repeat(128)), "字".repeat(128)),
            ("  词\r\n与\t字  ".into(), "词\r\n与\t字".into()),
        ] {
            assert_eq!(
                resolve_prefix(&text, TEMPLATE).unwrap(),
                resolve(&expected, TEMPLATE).unwrap()
            );
        }
        assert!(resolve_prefix(&format!("{}词", " ".repeat(128)), TEMPLATE).is_err());
        assert!(resolve_prefix(&format!("{}😀", " ".repeat(127)), TEMPLATE).is_err());
    }

    #[test]
    fn prefix_never_masks_an_unsafe_selection_or_creates_a_command() {
        let head = "a".repeat(128);
        for tail in [
            " 参考 D:/Synthetic/private.txt",
            "\npowershell -File private",
            "\t../private",
            "private\0",
            "private\u{1b}",
            "private\u{7f}",
        ] {
            let error = resolve_prefix(&format!("{head}{tail}"), TEMPLATE).unwrap_err();
            assert!(!error.contains("private"));
        }
        let truncated_exe = format!("{}.exes", "a".repeat(124));
        assert!(resolve(&truncated_exe, TEMPLATE).is_ok());
        assert!(resolve_prefix(&truncated_exe, TEMPLATE).is_err());
        assert!(resolve_prefix(
            &"a".repeat(crate::local_action::MAX_TEXT_UNITS + 1),
            TEMPLATE
        )
        .is_err());
    }

    #[test]
    fn prefix_inspects_only_the_complete_path_and_never_searches_a_rejected_file() {
        let path = format!("D:/Synthetic/{}.txt", "a".repeat(128));
        let resolved = resolve_with(&path, TEMPLATE, true, |raw| {
            assert_eq!(raw, path);
            Some(LocalPathKind::File)
        });
        assert_eq!(resolved.unwrap(), Destination::File(path.clone()));
        assert!(resolve_with(&path, TEMPLATE, true, |_| Some(LocalPathKind::Missing)).is_err());
        let executable = format!("{path}.exe");
        assert!(resolve_with(&executable, TEMPLATE, true, |_| unreachable!()).is_err());
    }

    #[test]
    fn wheel_search_sites_resolve_to_the_displayed_host_and_keep_path_guards() {
        use crate::selection_actions::{SearchSite, SelectionAction};
        assert_eq!(SelectionAction::search(), SearchSite::Google.action());
        assert_eq!(SearchSite::of(&SelectionAction::OpenLinks {}), None);
        for site in SearchSite::ALL {
            let action = site.action();
            action.validate().unwrap();
            assert_eq!(SearchSite::of(&action), Some(site));
            assert_eq!(action.detail(), format!("搜索选中 · {}", site.host()));
            assert_eq!(
                resolve(" 词 & 1 ", site.template()).unwrap(),
                Destination::Web(format!(
                    "https://{}/search?q=%E8%AF%8D%20%26%201",
                    site.host()
                ))
            );
            assert!(resolve(r"C:\sample\tool.exe", site.template()).is_err());
            let custom = SelectionAction::SearchOrOpenFile {
                url: format!("{}&custom=1", site.template()),
            };
            assert_eq!(SearchSite::of(&custom), None);
        }
    }

    #[test]
    fn encodes_the_complete_query_without_changing_the_site() {
        assert_eq!(
            resolve("  普通词 & 😀  ", TEMPLATE).unwrap(),
            Destination::Web(
                "https://example.test/search?q=%E6%99%AE%E9%80%9A%E8%AF%8D%20%26%20%F0%9F%98%80"
                    .into()
            )
        );
        assert_eq!(
            resolve("a/b?#%+&=", "http://example.test:8080/wiki/%s").unwrap(),
            Destination::Web("http://example.test:8080/wiki/a%2Fb%3F%23%25%2B%26%3D".into())
        );
        for word in [
            "参考 https://example.test/path?q=1",
            "Node.js https://example.com",
            "中文/英文",
            "网址：https://example.test/%E4%B8%AD/section",
            "HTTP://example.test/one/two",
            "A/B 测试",
        ] {
            assert!(matches!(resolve(word, TEMPLATE), Ok(Destination::Web(_))));
        }
        for n in [129, 2048] {
            assert_eq!(
                resolve(&"😀".repeat(n), TEMPLATE).unwrap(),
                Destination::Web(format!(
                    "https://example.test/search?q={}",
                    "%F0%9F%98%80".repeat(n)
                ))
            );
        }
        for invalid in ["", " \t", "a\0b", &"中".repeat(2049)] {
            assert!(resolve(invalid, TEMPLATE).is_err());
        }
    }

    #[test]
    fn template_rejects_ambiguous_authority_and_placeholders_before_inspection() {
        for invalid in [
            "file:///D:/%s",
            "https://%s.example.test/",
            "https://example.test:%s/",
            "https://example.test@other.test/%s",
            "https://@example.test/%s",
            "https:///example.test/%s",
            "https://example.test:65536/%s",
            "https://example.test/without",
            "https://example.test/%s?q=%s",
            "https://example.test/#%s",
            "https://example.test/with space/%s",
            "https://example.test\\@other.test/%s",
            &format!("https://example.test/{}%s", "a".repeat(2048)),
        ] {
            assert!(
                resolve_with("D:/Synthetic/a.txt", invalid, false, |_| unreachable!()).is_err()
            );
        }
    }

    #[test]
    fn only_a_confirmed_regular_document_keeps_the_original_path() {
        for path in [
            r"D:\Synthetic\测试 😀.txt",
            "d:/Synthetic/资料 100% #1.PDF",
            "D:/Synthetic/main.rs",
            "D:/Synthetic/Cargo.toml",
            "D:/Synthetic/package.json",
            "D:/Synthetic/README.md",
            "D:/Synthetic/notes.docx",
        ] {
            let result = resolve_with(path, TEMPLATE, false, |raw| {
                assert_eq!(raw, path);
                Some(LocalPathKind::File)
            });
            assert_eq!(result.unwrap(), Destination::File(path.into()));
            for kind in [
                Some(LocalPathKind::Directory),
                Some(LocalPathKind::Missing),
                Some(LocalPathKind::Other),
                None,
            ] {
                let error = resolve_with(path, TEMPLATE, false, |_| kind).unwrap_err();
                assert!(!error.contains("Synthetic"));
            }
        }
    }

    #[test]
    fn ambiguous_paths_and_executable_files_never_fall_back_to_search() {
        for text in [
            "参考 D:/Synthetic/private.txt",
            "位置C:/Synthetic/private.txt",
            r#"路径 "d:\Synthetic\private.txt""#,
            "混合内容 file:///private.txt",
            "来源 //server/share/doc",
            "来源://server/share/private.txt",
            "路径:/Users/alex/private.txt",
            "src/secret/config",
            "参考 https://example.test/one/two src/secret/config",
            "https://example.test/page，路径:/Users/alex/private.txt",
            "https:///private.txt",
            r"\\server\share\private.txt",
            "参考 %USERPROFILE%/a.txt",
            "参考 %Private Files%/name",
            "参考 $env:LOCALAPPDATA/private",
            "路径 c:relative.txt",
            "路径 ../private",
            "路径 ~/private",
            "docs/private.txt",
            "/home/private.txt",
            "C:/Synthetic/a.txt\r\nD:/Synthetic/b.txt",
            "C:/Synthetic/a.txt D:/Synthetic/b.txt",
            "'C:/Synthetic/a.txt'",
            " C:/Synthetic/a.txt",
            "C:/Synthetic/a.txt ",
            "D:/Synthetic/a.txt:stream.txt",
            "cmd /c echo private",
            "powershell -File private",
        ] {
            let error = resolve_with(text, TEMPLATE, false, |_| unreachable!()).unwrap_err();
            assert!(!error.contains("private"));
        }
        for ext in [
            "EXE", "com", "scr", "lnk", "url", "cmd", "bat", "ps1", "vbs", "js", "py", "sh", "msi",
            "reg", "hta", "docm", "xlsm", "unknown",
        ] {
            let text = format!("D:/Synthetic/notes.txt.{ext}");
            assert!(resolve_with(&text, TEMPLATE, false, |_| unreachable!()).is_err());
        }
    }
}
