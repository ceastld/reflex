//! 内置起草使用与执行器相同的动作模型，额外限制能由模型直接指定的打开目标。
use crate::{
    browser_actions::BrowserCommand,
    local_action::{expand_template, LocalStep},
    settings::ActionSpec,
};

pub(super) fn validate(
    action: &ActionSpec,
    process_scope: &serde_json::Value,
) -> Result<(), String> {
    match action {
        ActionSpec::Notification
        | ActionSpec::ShowPanel
        | ActionSpec::ShowSearch
        | ActionSpec::Window(_) => Ok(()),
        ActionSpec::SendShortcut(shortcut) => shortcut.validate(),
        ActionSpec::AdjustSystem(adjustment) => adjustment.validate(),
        ActionSpec::Local(local) => {
            local.validate()?;
            for (index, step) in local.steps.iter().enumerate() {
                validate_step(step).map_err(|reason| format!("第 {} 步：{reason}", index + 1))?;
            }
            Ok(())
        }
        ActionSpec::Browser(browser) => {
            browser.validate()?;
            match &browser.command {
                BrowserCommand::OpenBlank | BrowserCommand::OpenIncognito => {
                    let allow = process_scope["allow"].as_array().map(Vec::as_slice);
                    let process = match allow {
                        Some([name]) => name
                            .as_str()
                            .and_then(omnitrigger_core::canonical_process_name),
                        _ => None,
                    };
                    if process.as_deref() == Some("chrome") {
                        Ok(())
                    } else {
                        Err(format!("{}需要将触发范围限定为 Chrome。", browser.label()))
                    }
                }
                BrowserCommand::NewTab { url: Some(url) } => web_address(url),
                BrowserCommand::NewTab { url: None }
                | BrowserCommand::CloseTab
                | BrowserCommand::ReloadTab
                | BrowserCommand::DuplicateTab
                | BrowserCommand::TogglePin
                | BrowserCommand::ToggleMute
                | BrowserCommand::NextTab
                | BrowserCommand::PreviousTab
                | BrowserCommand::GoBack
                | BrowserCommand::GoForward
                | BrowserCommand::RestoreTab
                | BrowserCommand::CopyUrl
                | BrowserCommand::CopyMarkdown
                | BrowserCommand::CopyTitleUrl
                | BrowserCommand::NewWindow => Ok(()),
                BrowserCommand::Call { .. } => Err("内置起草仅支持预设浏览器操作。".into()),
            }
        }
        _ => Err("内置起草不支持此动作，请在动作库中手动选择。".into()),
    }
}

fn validate_step(step: &LocalStep) -> Result<(), String> {
    match step {
        LocalStep::Open { target } => {
            // 沿用执行时的 $$ 转义规则，但不接受任何变量拼接出的打开目标。
            let fixed = expand_template(target, &Default::default())
                .map_err(|_| "打开网页需要固定网址。要提取文本中的网址，请使用 open_urls。")?;
            web_address(&fixed)
        }
        // LocalAction::validate 已检查唯一的 %s。占位符只能在站点之后。
        LocalStep::WebSearch { url, .. } => {
            let before_query = url.split_once("%s").map(|(before, _)| before).unwrap_or("");
            if !before_query
                .split_once("://")
                .is_some_and(|(_, rest)| rest.contains(['/', '?', '#']))
            {
                return Err("搜索网址中的 %s 不能替换站点或端口。".into());
            }
            web_address(url)
        }
        // OpenUrls 在执行时仅提取 http(s) 与 www. 网页，不直接打开原文本。
        LocalStep::OpenUrls { .. }
        | LocalStep::SendShortcut { .. }
        | LocalStep::KeyTap { .. }
        | LocalStep::KeySequence { .. }
        | LocalStep::InputText { .. }
        | LocalStep::SetClipboard { .. }
        | LocalStep::ReadClipboard { .. }
        | LocalStep::SetVariable { .. }
        | LocalStep::Delay { .. }
        | LocalStep::CopySelection { .. }
        | LocalStep::ReadWindowTitle { .. } => Ok(()),
    }
}

fn web_address(value: &str) -> Result<(), String> {
    if omnitrigger_windows::validate_open_target(value).is_ok()
        && url::Url::parse(value).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
    {
        Ok(())
    } else {
        Err("内置起草只接受不含账号和密码的 HTTP 或 HTTPS 网页地址。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn check(value: Value) -> Result<(), String> {
        validate(&serde_json::from_value(value).unwrap(), &Value::Null)
    }

    fn local(steps: Value) -> Result<(), String> {
        check(json!({"kind":"local","version":1,"steps":steps}))
    }

    #[test]
    fn composed_steps_reuse_template_and_timing_checks() {
        local(json!([
            {"kind":"read_window_title","variable":"title","strip_app_name":true},
            {"kind":"copy_selection","variable":"selection"},
            {"kind":"set_clipboard","text":"${title} · ${selection}"},
            {"kind":"delay","milliseconds":50},
            {"kind":"send_shortcut","keys":[162,86]}
        ]))
        .unwrap();
        local(json!([
            {"kind":"read_clipboard","variable":"clip"},
            {"kind":"open_urls","text":"${clip}"}
        ]))
        .unwrap();
        assert!(local(json!([{"kind":"input_text","text":"${missing}"}])).is_err());
        assert!(local(json!([{"kind":"delay","milliseconds":5001}])).is_err());
    }

    #[test]
    fn open_and_new_tab_are_limited_to_web_pages() {
        local(json!([{"kind":"open","target":"https://example.org/a?cost=$$1"}])).unwrap();
        check(
            json!({"kind":"browser","command":{"operation":"new_tab","url":"HTTP://example.org"}}),
        )
        .unwrap();
        check(json!({"kind":"browser","command":{"operation":"toggle_mute"}})).unwrap();
        for op in ["copy_url", "copy_markdown", "copy_title_url"] {
            check(json!({"kind":"browser","command":{"operation":op}})).unwrap();
            assert!(
                check(json!({"kind":"browser","profile":"other","command":{"operation":op}}))
                    .is_err()
            );
        }
        for target in [
            r"C:\Tools\tool.exe",
            "file:///C:/Tools/tool.exe",
            "mailto:user@example.org",
            "javascript:alert(1)",
            "https://name:pass@example.org",
            "https://name@example.org",
            "https:///example.org",
            "https://example.org:bad",
        ] {
            assert!(
                local(json!([{"kind":"open","target":target}])).is_err(),
                "{target}"
            );
            assert!(
                check(json!({"kind":"browser","command":{"operation":"new_tab","url":target}}))
                    .is_err(),
                "{target}"
            );
        }
        let reason = local(json!([
            {"kind":"read_clipboard","variable":"suffix"},
            {"kind":"open","target":"https://example.org/${suffix}"}
        ]))
        .unwrap_err();
        assert!(reason.contains("第 2 步"));
        assert!(check(
            json!({"kind":"browser","command":{"operation":"call","method":"tabs.query","args":[]}})
        )
        .is_err());
        assert!(check(json!({"kind":"command","program":"tool.exe"})).is_err());
    }

    #[test]
    fn search_substitutes_text_only_after_a_fixed_site() {
        let search = |url: &str| {
            local(json!([
                {"kind":"copy_selection","variable":"q"},
                {"kind":"web_search","url":url,"query":"${q}"}
            ]))
        };
        for url in [
            "https://example.org/search?q=%s",
            "https://example.org/%s",
            "http://example.org?q=%s",
        ] {
            search(url).unwrap();
        }
        for url in [
            "https://%s.example.org/",
            "https://example.org:%s/",
            "https://a@b.org/%s",
            "https://example.org/%s?s=%s",
            "https://example.org/",
        ] {
            assert!(search(url).is_err(), "{url}");
        }
    }
}
