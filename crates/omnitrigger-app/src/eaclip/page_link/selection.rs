//! 整段选区必须是一个明确的网址。解析结果只用于默认标题，收藏保留原字符串。
use super::{capture_host, valid_url, Host};
use crate::selection_actions;
use omnitrigger_actions::CancellationToken;
use omnitrigger_windows::ScriptTarget;
use percent_encoding::percent_decode_str;
use regex::Regex;
use std::sync::LazyLock;
use url::{Host as UrlHost, Url};

const TARGET: &str = "请在原应用中选中网址并保持窗口在前台。";
const READ: &str = "无法完整读取选区，请缩短选区或在支持读取选中文本的应用中重试。";
const INVALID: &str = "请只选中一个完整的 HTTP 或 HTTPS 网址，不含账号、空格或其他文字。";
const CHANGED: &str = "选中的网址已变化，未保存。请重新选择。";
const UNAVAILABLE: &str = "未能连接 EaClip，未保存。请检查扩展状态。";

pub(super) fn title(address: &str) -> Option<String> {
    static INVISIBLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]").unwrap()
    });
    static ANOTHER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)https?:|www\.").unwrap());
    if !valid_url(address)
        || address.contains(['|', '^', '{', '}', '<', '>', '"', '\'', '\x60'])
        || address.ends_with([
            '.', ',', ';', '!', '?', '。', '，', '；', '！', '？', '）', '】', '》', '”',
        ])
    {
        return None;
    }
    let (_, rest) = address.split_once("://")?;
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    if authority.ends_with(':')
        || authority.contains('%')
        || tail.contains("://")
        || ANOTHER.is_match(tail)
        || tail
            .split('%')
            .skip(1)
            .any(|part| part.len() < 2 || !part.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit))
        || INVISIBLE.is_match(&percent_decode_str(address).decode_utf8().ok()?)
    {
        return None;
    }
    let mut depth = 0usize;
    for byte in tail.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let parsed = Url::parse(address).ok()?;
    let name = parsed.host_str()?;
    match parsed.host()? {
        UrlHost::Domain(_)
            if name.len() > 253
                || name.split('.').any(|part| {
                    !(1..=63).contains(&part.len())
                        || part.starts_with('-')
                        || part.ends_with('-')
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }) =>
        {
            None
        }
        // 不接受会被解析为其他形式的十六进制或缩写 IPv4。
        UrlHost::Ipv4(_) if authority.split(':').next() != Some(name) => None,
        _ => Some(name.to_owned()),
    }
}

pub(super) fn capture_with<T>(
    pid: u32,
    process: &str,
    mut current: impl FnMut() -> bool,
    mut read: impl FnMut() -> Result<String, String>,
    prepare: impl FnOnce() -> Result<(u32, T), String>,
) -> Result<(T, String, String), String> {
    if pid == 0
        || pid == std::process::id()
        || process.eq_ignore_ascii_case(super::super::EXE)
        || process.eq_ignore_ascii_case("cliphost-gpui.exe")
        || !current()
    {
        return Err(TARGET.into());
    }
    let address = read().map_err(|_| READ)?;
    let title = title(&address).ok_or(INVALID)?;
    if !current() {
        return Err(TARGET.into());
    }
    let (host_pid, host) = prepare().map_err(|_| UNAVAILABLE)?;
    if pid == host_pid || !current() {
        return Err(TARGET.into());
    }
    let confirmed = read().map_err(|_| READ)?;
    if !current() {
        return Err(TARGET.into());
    }
    if address != confirmed {
        return Err(CHANGED.into());
    }
    Ok((host, title, address))
}

pub(super) fn capture(
    target: &ScriptTarget,
    token: &CancellationToken,
    current: &dyn Fn() -> Result<(), String>,
) -> Result<(Host, String, String), String> {
    let info = target.info().map_err(|_| TARGET)?;
    if !info.is_foreground {
        return Err(TARGET.into());
    }
    capture_with(
        info.process_id,
        &info.process_name,
        || current().is_ok(),
        || selection_actions::read_text(target, token),
        || {
            let host = capture_host(current)?;
            Ok((host.peer.pid, host))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "https://example.test/a?key=PRIVATE";

    #[test]
    fn requires_one_complete_unambiguous_http_address() {
        for text in [
            "",
            "www.example.test",
            "见 https://example.test",
            "https://a.test https://b.test",
            "https://a.test\nhttps://a.test",
            "https://a.test/，https://b.test",
            "file:///C:/doc",
            "javascript:https://example.test",
            "https:///example.test",
            "https://user@example.test",
            "https://user:pass@example.test",
            "https://@example.test",
            "https://%65xample.test",
            "https://127.1",
            "https://a..test",
            "https://a.test:/path",
            "https://a.test\\b",
            "https://a.test/%",
            "https://a.test/%0a",
            "https://a.test/%GG",
            "https://a.test/\u{200b}",
            "https://a.test/\u{202e}",
            "https://a.test/%E2%80%8B",
            "https://a.test/\u{fe0f}",
            "https://a.test/foo)",
            "https://a.test/文。",
        ] {
            assert!(title(text).is_none(), "{text:?}");
        }
        assert_eq!(title("http://[::1]:88/test").as_deref(), Some("[::1]"));
        assert_eq!(
            title("https://例子.测试").as_deref(),
            Some("xn--fsqu00a.xn--0zwm56d")
        );
        let full = format!("{ADDRESS}{}", "a".repeat(8192 - ADDRESS.len()));
        assert!(title(&full).is_some());
        assert!(title(&format!("{full}a")).is_none());
    }

    #[test]
    fn caller_or_foreground_changes_never_open_a_review() {
        let pid = u32::MAX - 1;
        for (id, name) in [
            (std::process::id(), "self.exe"),
            (pid, "ClipHost-App.EXE"),
            (pid, "cliphost-gpui.exe"),
        ] {
            assert_eq!(
                capture_with::<()>(id, name, || true, || panic!(), || panic!()).unwrap_err(),
                TARGET
            );
        }
        for lost in 1..=4 {
            let mut calls = 0;
            let mut reads = 0;
            let result = capture_with(
                pid,
                "editor.exe",
                || {
                    calls += 1;
                    calls != lost
                },
                || {
                    reads += 1;
                    Ok(ADDRESS.into())
                },
                || Ok((1, ())),
            );
            assert_eq!(result.unwrap_err(), TARGET);
            assert_eq!(reads, lost / 2);
        }
        assert_eq!(
            capture_with(
                pid,
                "editor.exe",
                || true,
                || Ok(ADDRESS.into()),
                || Ok((pid, ())),
            )
            .unwrap_err(),
            TARGET
        );
    }

    #[test]
    fn selection_is_read_before_connect_and_compared_verbatim_after_connect() {
        let pid = u32::MAX - 1;
        for (first, expected) in [
            (Err("PRIVATE".to_owned()), READ),
            (Ok("PRIVATE".to_owned()), INVALID),
        ] {
            assert_eq!(
                capture_with::<()>(pid, "editor.exe", || true, || first.clone(), || panic!(),)
                    .unwrap_err(),
                expected
            );
        }
        let connected = std::cell::Cell::new(false);
        let result = capture_with(
            pid,
            "editor.exe",
            || true,
            || {
                Ok(if connected.get() {
                    ADDRESS.to_uppercase()
                } else {
                    ADDRESS.into()
                })
            },
            || {
                connected.set(true);
                Ok((1, ()))
            },
        );
        assert_eq!(result.unwrap_err(), CHANGED);
        let result = capture_with::<()>(
            pid,
            "editor.exe",
            || true,
            || Ok(ADDRESS.into()),
            || Err("PRIVATE".into()),
        );
        assert_eq!(result.unwrap_err(), UNAVAILABLE);
    }
}
