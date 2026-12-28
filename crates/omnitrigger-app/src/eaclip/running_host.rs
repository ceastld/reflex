//! 仅用于 --check-eaclip。运行实例可能与安装清单所指的版本不同。
use super::{Host, Verb, HISTORY_VERBS, WHEEL_VERBS};
use crate::{
    plugins::{PluginActionRef, Plugins},
    settings::Binding,
    wheels::Wheels,
    ActionSpec,
};
use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};

/// 保持前三个入口的输出顺序。只统计精确的插件引用，不根据格名推断用途。
pub(crate) fn saved_routes(catalog: &Plugins, bindings: &[Binding], wheels: &Wheels) -> Vec<Value> {
    let verbs = std::iter::once(Verb::FileMenu).chain(HISTORY_VERBS).chain(
        WHEEL_VERBS
            .into_iter()
            .filter(|verb| *verb != Verb::FileMenu),
    );
    let mut routes = Vec::new();
    for verb in verbs {
        let reference = PluginActionRef::eaclip(verb);
        let action = ActionSpec::Plugin(reference.clone());
        let active = bindings
            .iter()
            .filter(|item| item.enabled && item.action == action)
            .count();
        let slots = wheels
            .wheels
            .iter()
            .flat_map(|wheel| {
                wheel
                    .slots
                    .iter()
                    .chain(wheel.app_overrides.iter().flat_map(|app| &app.slots))
            })
            .filter(|slot| slot.action == action)
            .count();
        routes.push(json!({
            "action":verb.id(),
            "available": catalog.eaclip_verb(&reference, false).is_ok_and(|resolved| resolved == verb),
            "enabledBindings":active,
            "wheelSlots":slots,
        }));
    }
    routes
}

#[derive(Deserialize)]
struct AppInfo {
    #[serde(rename = "clipHost")]
    host: Build,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Build {
    file_version: String,
    assembly_version: String,
    is_debug_configuration: bool,
    runtime: String,
}

pub(super) fn read(host: &Host) -> Value {
    // ready 已核验进程及开发登记。可选诊断失败不改变已完成的就绪检查。
    let info = host.get::<AppInfo>("health/app-info").ok();
    summary(
        info,
        host.peer.registration.is_some(),
        host.check_owner().is_ok(),
    )
}

fn summary(info: Option<AppInfo>, registered: bool, same_owner: bool) -> Value {
    let Some(AppInfo { host }) = info else {
        return Value::Null;
    };
    if !same_owner
        || registered != host.is_debug_configuration
        || host.assembly_version != host.file_version
    {
        return Value::Null;
    }
    let Ok(version) = Version::parse(&host.file_version) else {
        return Value::Null;
    };
    // 不回显任意预发布或构建元数据，只输出受支持的版本和运行时。
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Value::Null;
    }
    let runtime = match host.runtime.as_str() {
        "gpui+rust" => "gpui+rust",
        "tauri+rust" => "tauri+rust",
        _ => return Value::Null,
    };
    let kind = if registered {
        "registeredDev"
    } else {
        "installed"
    };
    json!({"kind": kind, "version": version.to_string(), "runtime": runtime})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_exact_direct_references_including_overrides_and_scenes() {
        let mut catalog = Plugins::default();
        catalog.simulate_eaclip_install(Ok(Version::new(0, 34, 12)));
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        let plugin = |v| ActionSpec::Plugin(PluginActionRef::eaclip(v));
        wheel.slots[0].action = plugin(Verb::CollectCopy);
        wheel.slots[1].label = Verb::CollectCopy.wheel_label().to_owned();
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        let slots = &mut wheel.app_overrides[0].slots;
        slots[0].scene = Some("PRIVATE".into());
        slots[1].action = plugin(Verb::SavePageLink);
        let mut invalid = PluginActionRef::eaclip(Verb::SavePageLink);
        invalid.action_version += 1;
        slots[2].action = ActionSpec::Plugin(invalid);
        let mut binding = crate::settings::defaults().remove(0);
        binding.action = plugin(Verb::SaveSelectedLink);
        binding.enabled = true;
        let mut disabled = binding.clone();
        disabled.enabled = false;
        let rows = saved_routes(&catalog, &[binding, disabled], &wheels);
        assert_eq!(rows.len(), HISTORY_VERBS.len() + WHEEL_VERBS.len());
        assert_eq!(rows[0]["action"], "file-menu");
        assert_eq!(rows[1]["action"], "clip-toggle");
        assert_eq!(rows[2]["action"], "search-toggle");
        for verb in HISTORY_VERBS.into_iter().chain(WHEEL_VERBS) {
            let row = rows.iter().find(|r| r["action"] == verb.id()).unwrap();
            let slots = match verb {
                Verb::CollectCopy => 2,
                Verb::SavePageLink => 1,
                _ => 0,
            };
            assert_eq!(
                *row,
                json!({
                    "action": verb.id(), "available": true, "wheelSlots": slots,
                    "enabledBindings": usize::from(verb == Verb::SaveSelectedLink),
                })
            );
        }
    }

    fn info(debug: bool) -> Value {
        json!({
            "clipHost": {
                "fileVersion": "0.34.11",
                "assemblyVersion": "0.34.11",
                "isDebugConfiguration": debug,
                "runtime": "gpui+rust",
                "path": "PRIVATE",
                "processId": 17
            },
            "quicker": {"connected": true}
        })
    }

    #[test]
    fn only_verified_host_fields_are_reported() {
        for (registered, kind) in [(false, "installed"), (true, "registeredDev")] {
            let data = serde_json::from_value(info(registered)).unwrap();
            assert_eq!(
                summary(Some(data), registered, true),
                json!({"kind":kind,"version":"0.34.11","runtime":"gpui+rust"})
            );
        }
        let mut release = info(false);
        release["clipHost"]["runtime"] = json!("tauri+rust");
        assert_eq!(
            summary(serde_json::from_value(release).ok(), false, true)["runtime"],
            "tauri+rust"
        );
    }

    #[test]
    fn changed_owner_incomplete_or_untrusted_build_metadata_never_leaks() {
        let read = |value| serde_json::from_value::<AppInfo>(value).ok();
        assert!(summary(read(info(true)), true, false).is_null());
        assert!(summary(read(info(true)), false, true).is_null());
        assert!(summary(None, true, true).is_null());
        for (field, value) in [
            ("assemblyVersion", json!("0.34.10")),
            ("fileVersion", Value::Null),
            ("isDebugConfiguration", json!("true")),
            ("runtime", json!("gpui+rust PRIVATE")),
        ] {
            let mut payload = info(true);
            payload["clipHost"][field] = value;
            assert!(summary(read(payload), true, true).is_null());
        }
        for bad in ["0.34", "PRIVATE", "1.2.3-PRIVATE", "1.2.3+PRIVATE"] {
            let mut payload = info(false);
            payload["clipHost"]["fileVersion"] = json!(bad);
            payload["clipHost"]["assemblyVersion"] = json!(bad);
            assert!(summary(read(payload), false, true).is_null());
        }
    }
}
