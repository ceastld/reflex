//! 先核对完整选区，再交给勾选窗口。错误不包含原文，展示标签不包含查询或锚点正文。
use crate::local_action::MAX_OPEN_URLS;
use omnitrigger_windows::{validate_open_target, MAX_SELECTION_UTF16_UNITS};
use regex::Regex;
use std::sync::LazyLock;
use url::{Host, Position, Url};

const INVALID: &str = "网址不完整或有歧义，请只选择明确的网页链接，用空格或换行分隔。";
static START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)https?:|www\.").unwrap());

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub url: String,
    pub label: String,
}

pub(crate) fn extract(text: &str) -> Result<Vec<Link>, String> {
    if text
        .encode_utf16()
        .take(MAX_SELECTION_UTF16_UNITS + 1)
        .count()
        > MAX_SELECTION_UTF16_UNITS
    {
        return Err("选区过长，请缩短后重试。".into());
    }
    if text.trim().is_empty() {
        return Err("请先选中包含网址的文字。".into());
    }
    // 避免把命令、路径和其他协议中的网址片段单独打开。
    static UNSAFE_TEXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)[\p{Cf}\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\\]",
            r"|(?:^|\s)(?:(?:cmd|pwsh|powershell|explorer|start|curl|wget)(?:\.exe)?\s|[a-z]:/|\.{1,2}/)",
            r#"|(?:^|[\s"'(\p{Han}，。；、：！？（【「《“‘])(?:file|javascript|data|mailto):"#,
        )).unwrap()
    });
    if UNSAFE_TEXT.is_match(text) {
        return Err(INVALID.into());
    }
    let mut links = Vec::<Link>::new();
    for token in
        text.split(|c: char| c.is_whitespace() || "，。；、：！？（）【】「」《》“”‘’".contains(c))
    {
        let Some(start) = START.find(token) else {
            if token.contains("://") {
                return Err(INVALID.into());
            }
            continue;
        };
        let (prefix, raw) = token.split_at(start.start());
        let url = parse(prefix, raw, start.as_str().eq_ignore_ascii_case("www."))?;
        if links.iter().any(|item| item.url == url.as_str()) {
            continue;
        }
        if links.len() == MAX_OPEN_URLS {
            return Err(format!(
                "选区包含超过 {MAX_OPEN_URLS} 个不同网址，请分批选择。"
            ));
        }
        let label = label(&url, links.len() + 1);
        links.push(Link {
            url: url.into(),
            label,
        });
    }
    if links.is_empty() {
        return Err("选区里没有 HTTP、HTTPS 或 www. 网址。".into());
    }
    Ok(links)
}

fn parse(prefix: &str, raw: &str, bare: bool) -> Result<Url, &'static str> {
    static PREFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^\p{Han}*[(\[{<"'\x60]?$"#).unwrap());
    if !PREFIX.is_match(prefix) {
        return Err(INVALID);
    }
    let mut raw = raw.trim_end_matches(['.', ',', ';', '!', '?']);
    if let Some(open) = prefix.chars().next_back().filter(char::is_ascii) {
        let closing = match open {
            '(' => ')',
            '[' => ']',
            '{' => '}',
            '<' => '>',
            quote => quote,
        };
        raw = raw.strip_suffix(closing).ok_or(INVALID)?;
    }
    let address = if bare {
        format!("https://{raw}")
    } else {
        raw.to_owned()
    };
    let (scheme, rest) = address.split_once("://").ok_or(INVALID)?;
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || authority.is_empty()
        || authority.ends_with(':')
        || authority.contains(['@', '%'])
        || raw.contains(['|', '^', '{', '}', '<', '>', '"', '\'', '\x60'])
        || tail.contains("://")
        || START.is_match(tail)
        || raw
            .split('%')
            .skip(1)
            .any(|s| s.len() < 2 || !s.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit))
    {
        return Err(INVALID);
    }
    let mut depth = 0usize;
    for byte in raw.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1).ok_or(INVALID)?,
            _ => {}
        }
    }
    if depth != 0 {
        return Err(INVALID);
    }
    let url = Url::parse(&address).map_err(|_| INVALID)?;
    match url.host().ok_or(INVALID)? {
        Host::Domain(name) if !valid_domain(name, bare) => return Err(INVALID),
        // 拒绝 127.1、十六进制等会被 URL 解析器改写成其他地址的形式。
        Host::Ipv4(_) if authority.split(':').next() != url.host_str() => return Err(INVALID),
        _ => {}
    }
    validate_open_target(url.as_str()).map_err(|_| "网址编码后超过系统打开上限，请缩短后重试。")?;
    Ok(url)
}

fn valid_domain(name: &str, bare: bool) -> bool {
    name.len() <= 253
        && (!bare || name.split('.').count() >= 3)
        && name.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn label(url: &Url, index: usize) -> String {
    let mut label = format!("{index}. {}", &url[..Position::BeforePath]);
    let path = url.path();
    label.extend(path.chars().take(96));
    if label.len() > 250 {
        label.truncate(250); // HTTP(S) 网址已序列化为 ASCII。
        label.push('…');
    } else if path.len() > 96 {
        label.push('…');
    }
    if url.query().is_some() {
        label.push_str("?…");
    }
    if url.fragment().is_some() {
        label.push_str("#…");
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_first_occurrence_and_masks_each_query_and_fragment() {
        let links = extract(concat!(
            "地址：https://a.test/x?q=PRIVATE#section。见www.b.test，或 (http://c.test/p) ",
            "和 HTTPS://WWW.B.TEST:443/，再见 https://a.test/x?q=PRIVATE#section, ",
            "https://a.test/x?q=OTHER#second",
        ))
        .unwrap();
        assert_eq!(links.len(), 4);
        assert_eq!(links[0].url, "https://a.test/x?q=PRIVATE#section");
        assert_eq!(links[0].label, "1. https://a.test/x?…#…");
        assert_eq!(links[1].url, "https://www.b.test/");
        assert_eq!(links[2].url, "http://c.test/p");
        assert_eq!(links[3].label, "4. https://a.test/x?…#…");
    }

    #[test]
    fn peels_wrappers_and_keeps_balanced_parentheses_in_paths() {
        let url = "https://example.test/wiki/Item_(A)";
        for text in [
            format!("See \"{url}\"."),
            format!("访问<{url}>。"),
            format!("({url})"),
            format!("参见（{url}）。 另见 {url},"),
        ] {
            let links = extract(&text).unwrap();
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].url, url);
        }
        let links = extract("http://[::1]:8080/页").unwrap();
        assert_eq!(links[0].url, "http://[::1]:8080/%E9%A1%B5");
    }

    #[test]
    fn rejects_the_whole_batch_without_echoing_selection() {
        for bad in [
            r"C:\www.bad.test",
            "//www.bad.test",
            "file:///www.bad.test",
            "cmd /c start https://bad.test/",
            "javascript:alert(\"https://bad.test/\")",
            "ftp://bad.test",
            "test@www.bad.test",
            "https://user:pass@bad.test/",
            "https://u'ser:pass@bad.test/",
            "https://@bad.test/",
            "https:///bad.test/",
            "http://",
            "www.",
            "https://bad.test/a)",
            "https://bad.test/a\"b",
            "https://127.1/",
            "https://0x7f000001/",
            "https://a.test:99999/",
            "https://b.test/x,https://c.test/",
            "https://b.test/%xx",
            "https://exam\u{200b}ple.test/",
            r"https://b.test\/x",
            "请看：ftp://bad.test",
        ] {
            let text = format!("https://a.test/?q=PRIVATE\n{bad}");
            assert_eq!(extract(&text).unwrap_err(), INVALID, "{bad}");
        }
    }

    #[test]
    fn counts_only_distinct_links_and_never_truncates_the_batch() {
        let urls = (0..MAX_OPEN_URLS)
            .map(|i| format!("https://example.test/{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let repeated = format!("{urls}\nhttps://example.test/2");
        assert_eq!(extract(&repeated).unwrap().len(), MAX_OPEN_URLS);
        assert!(extract(&format!("{urls}\nhttps://new.test")).is_err());
    }

    #[test]
    fn rejects_empty_and_oversized_input_and_only_shortens_labels() {
        assert!(extract(" \r\n").is_err());
        assert!(extract("无网址").is_err());
        let long = "😀".repeat(MAX_SELECTION_UTF16_UNITS / 2);
        assert!(extract(&format!("{long} https://example.test")).is_err());
        assert!(extract(&format!("https://example.test/{}", "正".repeat(4000))).is_err());
        let address = format!("https://example.test/{}?SECRET#section", "x".repeat(120));
        let links = extract(&address).unwrap();
        assert_eq!(links[0].url, address);
        assert_eq!(
            links[0].label,
            format!("1. https://example.test/{}…?…#…", "x".repeat(95))
        );
    }
}
