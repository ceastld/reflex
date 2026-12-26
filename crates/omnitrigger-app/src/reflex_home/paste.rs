//! 网页只能选择固定选项。由桌面端构造新增绑定，继续走本地检查与确认。
use super::{is_incognito, ActionSpec, Request};
use omnitrigger_actions::ActionCall;
use serde_json::json;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan<'a> {
    reflex: u8,
    action: &'a str,
    hold: &'a str,
    press: &'a str,
    scope: &'a str,
}

const INVALID: &str = "请先在 Alinko 复制一份 Reflex 方案，再点「粘贴方案」。";

pub(super) fn request(
    text: &str,
    mut defaults: impl Iterator<Item = ActionCall>,
) -> Result<Request, &'static str> {
    // serde 的结构体还支持位置数组，此处只接受带字段名的对象。
    if text.len() > 1024 || !text.trim_start().starts_with('{') {
        return Err(INVALID);
    }
    let plan: Plan<'_> = serde_json::from_str(text).map_err(|_| INVALID)?;
    if plan.reflex != 1 {
        return Err("不支持这个方案版本，请更新 Reflex 或重新复制。");
    }
    let held = match plan.hold {
        "CapsLock" => json!({"kind":"key","value":20}),
        "Ctrl" => json!({"kind":"key","value":162}),
        "Alt" => json!({"kind":"key","value":164}),
        "Shift" => json!({"kind":"key","value":160}),
        "X1" => json!({"kind":"x1"}),
        "X2" => json!({"kind":"x2"}),
        _ => return Err(INVALID),
    };
    let activation = match plan.press.as_bytes() {
        b"WheelUp" => json!({"kind":"wheel_up"}),
        b"WheelDown" => json!({"kind":"wheel_down"}),
        [key] if key.is_ascii_uppercase() || key.is_ascii_digit() => {
            json!({"kind":"press","value":{"kind":"key","value":key}})
        }
        _ => return Err(INVALID),
    };
    let allow = match plan.scope {
        "all" => None,
        "browsers" => Some(json!(["chrome", "msedge", "firefox"])),
        "chrome" | "msedge" | "firefox" | "notepad" | "explorer" => Some(json!([plan.scope])),
        _ => return Err(INVALID),
    };
    let (title, action) = match plan.action {
        "incognito" | "duplicate_tab" | "toggle_mute" | "toggle_pin" if plan.scope != "chrome" => {
            return Err("这个操作只能在 Chrome 中使用。");
        }
        "incognito" => {
            let call = defaults
                .find(|call| is_incognito(call) && call.input == json!({}))
                .ok_or("请先安装「在无痕窗口打开当前标签页」，再到动作库重新加载。")?;
            ("无痕打开当前页", json!(ActionSpec::Invoke(call)))
        }
        "duplicate_tab" | "toggle_mute" | "toggle_pin" => {
            let name = match plan.action {
                "duplicate_tab" => "复制标签页",
                "toggle_mute" => "切换标签页静音",
                _ => "切换标签页固定",
            };
            (
                name,
                json!({"kind":"browser","command":{"operation":plan.action}}),
            )
        }
        "next_tab" | "previous_tab"
            if !matches!(plan.scope, "browsers" | "chrome" | "msedge" | "firefox") =>
        {
            return Err("切换标签页需要选择浏览器范围。");
        }
        "next_tab" => ("下一标签页", json!({"kind":"send_shortcut","keys":[162,9]})),
        "previous_tab" => (
            "上一标签页",
            json!({"kind":"send_shortcut","keys":[162,160,9]}),
        ),
        "copy_title" => (
            "复制窗口标题",
            json!({"kind":"local","version":1,"steps":[
                {"kind":"read_window_title","variable":"title","strip_app_name":true},
                {"kind":"set_clipboard","text":"${title}"}
            ]}),
        ),
        "volume_up" | "volume_down" => {
            let (name, delta) = if plan.action == "volume_up" {
                ("增大音量", 5)
            } else {
                ("减小音量", -5)
            };
            (
                name,
                json!({"kind":"adjust_system","target":"volume","delta_percent":delta}),
            )
        }
        "show_search" => ("快速搜索", json!({"kind":"show_search"})),
        "show_panel" => ("触发面板", json!({"kind":"show_panel"})),
        _ => return Err(INVALID),
    };
    let mut change = json!({
        "message":title, "enabled":true, "held":[held], "activation":activation, "action":action
    });
    if let Some(allow) = allow {
        change["process_scope"] = json!({"allow":allow});
    }
    Ok(Request {
        title: title.into(),
        base: None,
        changes: vec![change],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::reflex;

    const EXAMPLE: &str =
        r#"{"reflex":1,"action":"incognito","hold":"CapsLock","press":"I","scope":"chrome"}"#;

    #[test]
    fn incognito_requires_the_installed_default_and_local_availability() {
        let call: ActionCall = serde_json::from_str(include_str!(
            "../../../../examples/actions/browser-incognito/call.json"
        ))
        .unwrap();
        assert!(request(EXAMPLE, std::iter::empty()).is_err());
        let mut other = call.clone();
        other.action_version += 1;
        let mut custom = call.clone();
        custom.input = json!({"profile":"other"});
        assert!(request(EXAMPLE, [other, custom].into_iter()).is_err());
        let plan = request(EXAMPLE, std::iter::once(call.clone())).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bindings.json");
        assert!(
            reflex::stage_checked(&path, plan.clone(), true, |_| Some("缺少宿主".into())).is_err()
        );
        assert!(reflex::pending(&path, false).unwrap().is_none());
        let draft = reflex::stage_checked(&path, plan, true, |_| None).unwrap();
        assert_eq!(draft.ids.len(), 1);
        let item = draft.after(draft.ids[0]).unwrap();
        assert_eq!(item.action, ActionSpec::Invoke(call));
        assert_eq!(
            reflex::binding_value(item)["process_scope"]["allow"],
            json!(["chrome"])
        );
        assert!(!path.exists());
    }

    #[test]
    fn builtins_generate_one_new_binding_that_passes_desktop_review() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bindings.json");
        for (action, scope, hold, press) in [
            ("duplicate_tab", "chrome", "Ctrl", "9"),
            ("toggle_mute", "chrome", "Alt", "M"),
            ("toggle_pin", "chrome", "Shift", "P"),
            ("next_tab", "browsers", "X1", "WheelDown"),
            ("previous_tab", "msedge", "X2", "WheelUp"),
            ("copy_title", "notepad", "CapsLock", "J"),
            ("volume_up", "all", "X2", "WheelUp"),
            ("volume_down", "firefox", "X2", "WheelDown"),
            ("show_search", "explorer", "CapsLock", "F"),
            ("show_panel", "all", "CapsLock", "0"),
        ] {
            let raw = json!({"reflex":1,"action":action,"scope":scope,"hold":hold,"press":press});
            let plan = request(&raw.to_string(), std::iter::empty()).unwrap();
            assert!(plan.base.is_none());
            assert_eq!(plan.changes.len(), 1);
            let item = &plan.changes[0];
            assert!(item.get("id").is_none());
            assert_eq!(item["enabled"], true);
            match scope {
                "all" => assert!(item.get("process_scope").is_none()),
                "browsers" => assert_eq!(
                    item["process_scope"]["allow"],
                    json!(["chrome", "msedge", "firefox"])
                ),
                app => assert_eq!(item["process_scope"]["allow"], json!([app])),
            }
            reflex::stage(&path, plan, false).unwrap();
        }
        assert!(!path.exists());
    }

    #[test]
    fn reject_unknown_data_broader_scopes_and_arbitrary_actions() {
        let valid = EXAMPLE.replace("incognito", "duplicate_tab");
        let reject = |raw: &str| assert!(request(raw, std::iter::empty()).is_err(), "{raw}");
        reject(r#"[1,"duplicate_tab","CapsLock","I","chrome"]"#);
        reject(r#"{"title":"草稿","changes":[{"action":{"kind":"command"}}]}"#);
        reject(&format!("{valid}{}", " ".repeat(1024)));
        reject(&format!("{valid}{valid}"));
        for (from, to) in [
            ("1", "2"),
            ("1", "\"1\""),
            ("1", "true"),
            ("1", "1,\"reflex\":1"),
            ("1", "1,\"id\":2"),
            ("1", "1,\"input\":{}"),
            ("\"duplicate_tab\"", "{\"kind\":\"command\"}"),
            ("duplicate_tab", "invoke"),
            ("duplicate_tab", "close_tab"),
            ("chrome", "all"),
            ("chrome", "msedge"),
            ("chrome", "browsers"),
            ("CapsLock", "Win"),
            ("\"I\"", "73"),
            ("\"I\"", "\"i\""),
            ("\"I\"", "\"IJ\""),
            ("\"I\"", "\"９\""),
            (",\"scope\":\"chrome\"", ""),
        ] {
            reject(&valid.replace(from, to));
        }
        reject(
            &valid
                .replace("duplicate_tab", "next_tab")
                .replace("chrome", "all"),
        );
        reject(
            &valid
                .replace("duplicate_tab", "show_panel")
                .replace("chrome", "unknown"),
        );
    }
}
