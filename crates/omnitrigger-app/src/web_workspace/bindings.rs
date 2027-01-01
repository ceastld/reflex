use super::{revision, web_editable, INVALID, STALE};
use crate::settings::{self, reflex, ActionSpec};
use crate::wheels::Wheels;
use std::{collections::BTreeMap, path::Path};

const BUSY: &str = "本机配置正在保存或无法访问，请稍后重试。";
const CONFLICT: &str = "触发器开关有冲突，请检查引导层及其关联的鼠标组合。";

pub(super) fn apply(
    config: &Path,
    base: &str,
    changes: &BTreeMap<u64, bool>,
) -> Result<(), String> {
    if changes.is_empty() {
        return Err(INVALID.into());
    }
    // 与首页提交方案、桌面重载使用相同锁序。版本比较、动作许可检查和保存不可分开。
    let _proposal = reflex::wheel_routes::lock_without_proposal(config)
        .map_err(|_| "请先在本机处理待确认方案，或稍后重试。")?;
    let wheel_path = config.with_file_name("wheels.json");
    for path in [config, &wheel_path] {
        crate::script_runtime::check_local_path(path).map_err(|_| BUSY)?;
        let lock = settings::config_lock_path(path).map_err(|_| BUSY)?;
        crate::script_runtime::check_local_path(&lock).map_err(|_| BUSY)?;
    }
    let bindings_lock = settings::lock_config(config, "热键").map_err(|_| BUSY)?;
    let _wheels_lock = settings::lock_config(&wheel_path, "轮盘").map_err(|_| BUSY)?;
    if revision(config)? != base {
        return Err(STALE.into());
    }
    let previous = settings::load_from(config).map_err(|_| BUSY)?;
    let wheels = Wheels::load(config).map_err(|_| BUSY)?;
    let mut next = previous.clone();
    let mut matched = 0;
    for binding in &mut next {
        let Some(&enabled) = changes.get(&binding.spec.id) else {
            continue;
        };
        if !web_editable(binding) {
            return Err("此动作只能在本机 Reflex 中修改。".into());
        }
        if enabled
            && !binding.enabled
            && matches!(&binding.action,
            ActionSpec::ShowWheel(reference) if !wheels.wheels.iter().any(|wheel| wheel.id == reference.wheel_id))
        {
            return Err("触发器引用的轮盘不存在，请在本机修复后再启用。".into());
        }
        binding.enabled = enabled;
        matched += 1;
    }
    if matched != changes.len() || next == previous {
        return Err(INVALID.into());
    }
    settings::validate(&next).map_err(|_| CONFLICT)?;
    if revision(config)? != base {
        return Err(STALE.into());
    }
    reflex::save_enabled_locked(config, &bindings_lock, &previous, &next)
        .map_err(|_| "触发器未能保存，请检查本机配置并重新载入。".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::fs;

    fn document() -> Value {
        let mut command = reflex::binding_value(&settings::defaults()[0]);
        command["action"] = json!({"kind":"command","program":"local.exe","args":["private"]});
        command["enabled"] = false.into();
        json!({
            "version":25,
            "excluded_applications":["game"],
            "app_sets":{"browsers":["chrome","msedge"]},
            "scenes":{"browser":{"process_scope":{"allow":["@browsers"]}}},
            "bindings":[command, {
                "id":u64::MAX,"held":[],"scene":"browser","message":"复制","enabled":true,
                "activation":{"kind":"gesture","value":{"button":{"kind":"right"},"path":["right","down"]}},
                "action":{"kind":"send_shortcut","keys":[162,67]}
            }]
        })
    }

    #[test]
    fn updates_only_requested_switch_and_preserves_authored_gesture() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let mut expected = document();
        fs::write(&config, expected.to_string()).unwrap();
        let base = revision(&config).unwrap();
        apply(&config, &base, &BTreeMap::from([(u64::MAX, false)])).unwrap();
        expected["bindings"][1]["enabled"] = false.into();
        let stored = fs::read(&config).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&stored).unwrap(), expected);
        let error = apply(&config, &base, &BTreeMap::from([(u64::MAX, true)])).unwrap_err();
        assert_eq!(error, STALE);
        assert_eq!(fs::read(&config).unwrap(), stored);
    }

    #[test]
    fn invalid_or_protected_ids_and_missing_wheels_reject_the_entire_edit() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let mut value = document();
        for action in [
            value["bindings"][0]["action"].clone(),
            json!({"kind":"show_wheel","wheel_id":"absent"}),
        ] {
            value["bindings"][0]["action"] = action;
            let original = value.to_string();
            fs::write(&config, &original).unwrap();
            let base = revision(&config).unwrap();
            for changes in [
                BTreeMap::new(),
                BTreeMap::from([(u64::MAX, false), (1, true)]),
                BTreeMap::from([(u64::MAX, false), (2, true)]),
            ] {
                assert!(apply(&config, &base, &changes).is_err());
                assert_eq!(fs::read_to_string(&config).unwrap(), original);
            }
        }
    }

    #[test]
    fn validates_the_entire_enabled_set_and_preserves_legacy_backup() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let original = include_str!("../../../../examples/mouse-captured-leader.json");
        fs::write(&config, original).unwrap();
        let base = revision(&config).unwrap();
        let orphan = BTreeMap::from([(2, true), (3, true)]);
        assert_eq!(apply(&config, &base, &orphan).unwrap_err(), CONFLICT);
        assert_eq!(fs::read_to_string(&config).unwrap(), original);
        let valid = BTreeMap::from([(1, true), (3, true)]);
        apply(&config, &base, &valid).unwrap();
        let rows = settings::load_from(&config).unwrap();
        assert!(rows[0].enabled && rows[2].enabled && !rows[1].enabled);
        assert_eq!(
            fs::read_to_string(dir.path().join("bindings.json.v21.bak")).unwrap(),
            original
        );
    }

    #[test]
    fn rejects_pending_review_locked_files_and_stale_layout_before_first_save() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let layout = dir.path().join("wheels.json");
        let review = dir.path().join("bindings.json.reflex-review");
        let base = revision(&config).unwrap();
        let changes = BTreeMap::from([(1, false)]);
        for path in [&config, &layout, &review] {
            let _writer = settings::lock_config(path, "配置").unwrap();
            assert!(apply(&config, &base, &changes).is_err());
        }
        fs::write(&review, b"pending").unwrap();
        assert!(apply(&config, &base, &changes).is_err());
        assert_eq!(fs::read(&review).unwrap(), b"pending");
        fs::remove_file(&review).unwrap();
        fs::write(&layout, br#"{"version":8,"wheels":[]}"#).unwrap();
        assert_eq!(apply(&config, &base, &changes).unwrap_err(), STALE);
        assert!(!config.exists());
        apply(&config, &revision(&config).unwrap(), &changes).unwrap();
        assert!(!settings::load_from(&config).unwrap()[0].enabled);
    }
}
