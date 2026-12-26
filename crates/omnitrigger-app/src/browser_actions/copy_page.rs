//! 从触发前的 Chrome 窗口读取网页，只向动作记录交付写入状态。
use super::{BrowserCommand, Fault, ScriptTarget};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    LazyLock,
};

pub(super) const TARGET_REQUIRED: &str = "请从 Chrome 普通窗口触发，无法从这里确定原网页。";

pub(super) fn execute(
    command: &BrowserCommand,
    target: &ScriptTarget,
    stopping: &AtomicBool,
) -> Result<Value, Fault> {
    use crate::script_browser::{foreground_page, PageUse};
    let purpose = if matches!(command, BrowserCommand::CopyUrl) {
        PageUse::CopyUrl
    } else {
        PageUse::CopyWithTitle
    };
    copy_with(
        command,
        || foreground_page(target, purpose),
        || !stopping.load(Ordering::Acquire) && target.ensure_foreground().is_ok(),
        |text, check| omnitrigger_windows::write_clipboard_text_if(text, check),
    )
}

fn format_page(command: &BrowserCommand, title: String, url: String) -> Result<String, Fault> {
    let invalid = || Fault::before("invalid_text", "网页信息过长或含有无效字符。");
    // 先限制原文，再检查 Markdown 转义或拼接后的实际剪贴板长度。
    let check =
        |text: &str| omnitrigger_windows::validate_automation_text(text).map_err(|_| invalid());
    check(&url)?;
    if url.contains(['<', '>', '"']) {
        return Err(invalid());
    }
    if matches!(command, BrowserCommand::CopyUrl) {
        return Ok(url);
    }
    check(&title)?;
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err(invalid());
    }
    let text = match command {
        BrowserCommand::CopyTitleUrl => format!("{line}\r\n{url}"),
        BrowserCommand::CopyMarkdown => {
            static LABEL: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"[\\\[\]\x60*_~|<>&]").unwrap());
            static ENTITY: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"(?-u)&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z]\w*);").unwrap()
            });
            let label = LABEL.replace_all(&line, r"\$0");
            // 仅转义会被解析为实体的 &，保留普通查询分隔符。
            let address = ENTITY
                .replace_all(&url, "&amp;$1;")
                .replace('(', r"\(")
                .replace(')', r"\)");
            format!("[{label}]({address})")
        }
        _ => return Err(Fault::before("invalid_action", "不支持这种网页复制格式。")),
    };
    check(&text)?;
    Ok(text)
}

fn copy_with(
    command: &BrowserCommand,
    read: impl FnOnce() -> Result<(String, String), String>,
    ready: impl Fn() -> bool,
    write: impl FnOnce(&str, &mut dyn FnMut() -> Result<(), String>) -> Result<(), String>,
) -> Result<Value, Fault> {
    let (title, url) = read().map_err(|_| {
        Fault::before(
            "page_unavailable",
            "无法确认当前网页。请只连接一个 Chrome 配置，允许读取标签页并保持普通网页在前台。",
        )
    })?;
    let text = format_page(command, title, url)?;
    // 平台层在取得剪贴板后、清空前调用。清空一旦开始就不能断言原内容仍在。
    let mut allowed = None;
    let result = write(&text, &mut || {
        let ok = ready();
        allowed = Some(ok);
        ok.then_some(()).ok_or_else(|| TARGET_REQUIRED.into())
    });
    match allowed {
        None => Err(Fault::before("clipboard_unavailable", "无法打开剪贴板。")),
        Some(false) => Err(Fault::before(
            "target_changed",
            "原窗口已切换或动作已取消，未写入剪贴板。",
        )),
        Some(true) if result.is_ok() => Ok(json!({"written":true})),
        Some(true) => Err(Fault {
            code: "clipboard_failed".into(),
            message: "未能确认剪贴板写入。".into(),
            effect_state: Some("unknown".into()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BrowserCommand::{CopyMarkdown, CopyTitleUrl, CopyUrl};

    const ADDRESS: &str = "https://example.test/a(b)?x=1&amp;y=2&z=3#p";

    #[test]
    fn formats_once_and_only_reports_the_write_receipt() {
        for (command, expected) in [
            (CopyUrl, ADDRESS.to_owned()),
            (CopyTitleUrl, format!("资料 [1] *A* \\ <B> 🧪\r\n{ADDRESS}")),
            (CopyMarkdown, r"[资料 \[1\] \*A\* \\ \<B\> 🧪](https://example.test/a\(b\)?x=1&amp;amp;y=2&z=3#p)".into()),
        ] {
            let result = copy_with(
                &command,
                || Ok(("  资料\r\n[1] *A* \\ <B> 🧪  ".into(), ADDRESS.into())),
                || true,
                |text, check| {
                    check()?;
                    assert_eq!(text, expected);
                    Ok(())
                },
            );
            assert_eq!(result.unwrap(), json!({"written":true}));
        }
    }

    #[test]
    fn failed_read_or_over_limit_after_escaping_never_opens_the_clipboard() {
        for page in [
            Err(ADDRESS.into()),
            Ok(("[".repeat(32768), ADDRESS.into())),
            Ok(("🧪".repeat(32769), ADDRESS.into())),
        ] {
            let error = copy_with(
                &CopyMarkdown,
                || page,
                || panic!("不应复核写入"),
                |_, _| panic!("不应访问剪贴板"),
            )
            .unwrap_err();
            assert_eq!(error.effect_state.as_deref(), Some("not_started"));
            assert!(!error.message.contains(ADDRESS));
        }
    }

    #[test]
    fn rechecks_before_clearing_and_does_not_retry_or_echo_failed_writes() {
        for (ready, state) in [(false, "not_started"), (true, "unknown")] {
            let mut cleared = false;
            let error = copy_with(
                &CopyUrl,
                || Ok(("网页".into(), ADDRESS.into())),
                || ready,
                |text, check| {
                    check()?;
                    cleared = true;
                    Err(text.into())
                },
            )
            .unwrap_err();
            assert_eq!(cleared, ready);
            assert_eq!(error.effect_state.as_deref(), Some(state));
            assert!(!error.message.contains(ADDRESS));
        }
    }
}
