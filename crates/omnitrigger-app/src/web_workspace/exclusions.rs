//! 黑名单只传进程名。保存时沿用桌面端的配置升级、编辑历史和原子替换。
use super::{edit_bindings, read, revision, BUSY, STALE};
use crate::settings;
use omnitrigger_core::ExcludedApplications;
use omnitrigger_sync::WorkspaceData;
use serde_json::{json, Value};
use std::path::Path;

const INVALID_NAMES: &str = "请核对进程名，不能包含路径、重复名称或多余的扩展名。";

fn validate(names: Vec<String>) -> Result<ExcludedApplications, String> {
    let next = ExcludedApplications::new(names).map_err(|_| INVALID_NAMES)?;
    // 例如 name.exe.exe 去掉一次后缀后不能再次按 name.exe 保存，否则重载会变为 name。
    if ExcludedApplications::new(next.names().to_vec()).map_err(|_| INVALID_NAMES)? != next {
        return Err(INVALID_NAMES.into());
    }
    WorkspaceData {
        excluded_applications: Some(next.names().to_vec()),
        ..Default::default()
    }
    .validate()
    .map_err(|_| "进程名超出账号同步限制，请缩短名称后再保存。")?;
    Ok(next)
}

pub(super) fn view(
    config: &Path,
    account: &str,
    edit: Option<(String, Vec<String>)>,
) -> Result<Value, String> {
    let (rev, _, current) = read(config)?;
    let excluded = current.excluded_applications;
    let (rev, excluded) = if let Some((base, names)) = edit {
        if base != rev {
            return Err(STALE.into());
        }
        let next = validate(names)?;
        edit_bindings(config, &base, |lock| {
            if next != excluded {
                settings::save_excluded_applications_locked(config, lock, &excluded, &next)
                    .map_err(|_| "黑名单未能保存，请检查本机配置并重新载入。")?;
            }
            let stored = settings::load_trigger_configuration(config, true).map_err(|_| BUSY)?;
            if stored.excluded_applications != next {
                return Err(STALE.into());
            }
            Ok((revision(config)?, stored.excluded_applications))
        })?
    } else {
        (rev, excluded)
    };
    Ok(json!({"accountKey": account, "revision": rev, "excluded": excluded.names()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web_workspace::LocalRequest;
    use std::fs;

    fn save(config: &Path, base: &Value, names: &[&str]) -> Result<Value, String> {
        let revision = base["revision"].as_str().unwrap().to_owned();
        view(
            config,
            "device",
            Some((revision, names.iter().map(|s| s.to_string()).collect())),
        )
    }

    #[test]
    fn read_and_save_accept_only_their_own_fields() {
        let get = json!({"op":"exclusions","accountKey":"key"});
        let put = json!({"op":"saveExclusions","accountKey":"key","revision":"rev","excluded":[]});
        for valid in [get, put] {
            assert!(serde_json::from_value::<LocalRequest>(valid.clone()).is_ok());
            let mut invalid = valid;
            invalid["path"] = json!("other.json");
            assert!(serde_json::from_value::<LocalRequest>(invalid).is_err());
        }
        for invalid in [
            json!({"op":"exclusions","accountKey":"key","excluded":[]}),
            json!({"op":"saveExclusions","accountKey":"key","revision":"rev"}),
            json!({"op":"saveExclusions","accountKey":"key","excluded":[]}),
            json!({"op":"saveExclusions","accountKey":"key","revision":"rev","excluded":null}),
        ] {
            assert!(serde_json::from_value::<LocalRequest>(invalid).is_err());
        }
    }

    #[test]
    fn only_exclusions_change_and_the_result_never_exposes_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let mut expected = json!({
            "version":25, "excluded_applications":["game"],
            "app_sets":{"browsers":["chrome","msedge"]},
            "scenes":{"browser":{"process_scope":{"allow":["@browsers"]}}},
            "bindings":[{
                "id":u64::MAX, "held":[], "scene":"browser", "message":"我的脚本", "enabled":false,
                "activation":{"kind":"gesture","value":{"button":{"kind":"right"},"path":["right","down"]}},
                "action":{"kind":"command","program":"powershell.exe","args":["-File","private.ps1"]}
            }]
        });
        fs::write(&config, expected.to_string()).unwrap();
        let start = view(&config, "device", None).unwrap();
        assert_eq!(
            start,
            json!({"accountKey":"device","revision":revision(&config).unwrap(),"excluded":["game"]})
        );
        let saved = save(&config, &start, &["编辑器.exe", "Chrome.EXE"]).unwrap();
        assert_ne!(saved["revision"], start["revision"]);
        assert_eq!(
            saved,
            json!({"accountKey":"device","revision":revision(&config).unwrap(),"excluded":["chrome","编辑器"]})
        );
        assert_eq!(saved, view(&config, "device", None).unwrap());
        let stored = fs::read(&config).unwrap();
        expected["excluded_applications"] = saved["excluded"].clone();
        assert_eq!(serde_json::from_slice::<Value>(&stored).unwrap(), expected);
        assert_eq!(save(&config, &start, &[]).unwrap_err(), STALE);
        assert_eq!(fs::read(&config).unwrap(), stored);
        let empty = save(&config, &saved, &[]).unwrap();
        assert_eq!(empty["excluded"], json!([]));
        assert_eq!(view(&config, "device", None).unwrap(), empty);
        expected
            .as_object_mut()
            .unwrap()
            .remove("excluded_applications");
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&config).unwrap()).unwrap(),
            expected
        );
    }

    #[test]
    fn invalid_names_never_write_and_old_device_names_can_still_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let long = "a".repeat(257);
        let bytes = json!({"version":25,"bindings":[],"excluded_applications":[long]}).to_string();
        fs::write(&config, &bytes).unwrap();
        let start = view(&config, "device", None).unwrap();
        assert_eq!(start["excluded"], json!([long]));
        for bad in [
            "",
            "a;b",
            "C:/game.exe",
            "x*",
            "chrome.exe.exe",
            "a .exe",
            "GAME.exe",
            &long,
        ] {
            assert!(save(&config, &start, &["game", bad]).is_err());
            assert_eq!(fs::read_to_string(&config).unwrap(), bytes);
        }
        let mut large = (0..65).map(|i| format!("app{i}")).collect::<Vec<_>>();
        assert!(validate(large.clone()).is_err());
        large.pop();
        assert!(validate(large).is_ok());
        assert!(validate(vec![format!("{}.exe", "x".repeat(256))]).is_ok());
        save(&config, &start, &[]).unwrap();
    }

    #[test]
    fn checks_pending_edits_and_both_files_before_upgrading_a_legacy_profile() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let review = dir.path().join("bindings.json.reflex-review");
        let layout = dir.path().join("wheels.json");
        let legacy = include_str!("../../../../examples/mouse-captured-leader.json");
        fs::write(&config, legacy).unwrap();
        let start = view(&config, "device", None).unwrap();
        for file in [&config, &layout, &review] {
            let _writer = settings::lock_config(file, "测试").unwrap();
            assert!(save(&config, &start, &["app"]).is_err());
        }
        fs::write(&review, b"pending").unwrap();
        assert!(save(&config, &start, &["app"]).is_err());
        fs::remove_file(&review).unwrap();
        fs::write(&layout, br#"{"version":8,"wheels":[]}"#).unwrap();
        assert_eq!(save(&config, &start, &["app"]).unwrap_err(), STALE);
        assert_eq!(fs::read_to_string(&config).unwrap(), legacy);
        let current = view(&config, "device", None).unwrap();
        save(&config, &current, &["app"]).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("bindings.json.v21.bak")).unwrap(),
            legacy
        );
    }
}
