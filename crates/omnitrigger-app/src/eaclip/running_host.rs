//! 仅用于 --check-eaclip。运行实例可能与安装清单所指的版本不同。
use super::Host;
use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};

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
