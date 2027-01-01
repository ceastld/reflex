//! 本机网页只共用已启用同步的日常设备。登录会话与动作正文不进入网页。
use crate::{
    eaclip::Verb,
    profiles,
    settings::{self, ActionSpec},
    sync_client,
    wheels::Wheels,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::Path};

mod bindings;
mod exclusions;

const BUSY: &str = "本机配置正在保存或无法访问，请稍后重试。";
const INVALID: &str = "网页工作区请求无效。";
const STALE: &str = "本机配置已变化，请重新载入后再编辑。";
const LIMIT: u64 = 4 * 1024 * 1024;

pub(super) fn run(startup: &profiles::Startup) {
    let response = request(startup).unwrap_or_else(|error| json!({"error":error}));
    println!("{response}");
}

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum LocalRequest {
    Bindings {
        account_key: String,
    },
    SaveBindings {
        account_key: String,
        revision: String,
        enabled: BTreeMap<String, bool>,
    },
    Exclusions {
        account_key: String,
    },
    SaveExclusions {
        account_key: String,
        revision: String,
        excluded: Vec<String>,
    },
    Wheels {
        account_key: String,
    },
    SaveWheels {
        account_key: String,
        revision: String,
        file: Value,
    },
}

fn request(startup: &profiles::Startup) -> Result<Value, String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() as u64 > LIMIT {
        return Err("工作区请求超过大小限制。".into());
    }
    let input: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    let path = settings::path();
    if !matches!(
        input["op"].as_str(),
        Some(
            "wheels" | "saveWheels" | "bindings" | "saveBindings" | "exclusions" | "saveExclusions"
        )
    ) {
        return sync_client::web::handle(&path, input);
    }
    let changed = matches!(
        input["op"].as_str(),
        Some("saveWheels" | "saveBindings" | "saveExclusions")
    );
    let result = local(&path, input)?;
    // 桌面端收到通知后会在空闲时一起重载触发器、全局黑名单和轮盘。
    if changed {
        #[cfg(windows)]
        if let Ok(instance) = startup.workspace_key(&path) {
            let _ = omnitrigger_windows::WorkspaceInstance::notify_wheels_changed(&instance);
        }
    }
    Ok(result)
}

pub(super) fn local(path: &Path, input: Value) -> Result<Value, String> {
    let request: LocalRequest = serde_json::from_value(input).map_err(|_| INVALID)?;
    let key = match &request {
        LocalRequest::Bindings { account_key }
        | LocalRequest::SaveBindings { account_key, .. }
        | LocalRequest::Exclusions { account_key }
        | LocalRequest::SaveExclusions { account_key, .. }
        | LocalRequest::Wheels { account_key }
        | LocalRequest::SaveWheels { account_key, .. } => account_key.clone(),
    };
    sync_client::web::with_account(path, &key, || match request {
        LocalRequest::Wheels { .. } => workspace(path, &key, None),
        LocalRequest::SaveWheels { revision, file, .. } => {
            workspace(path, &key, Some((revision, file)))
        }
        LocalRequest::Exclusions { .. } => exclusions::view(path, &key, None),
        LocalRequest::SaveExclusions {
            revision, excluded, ..
        } => exclusions::view(path, &key, Some((revision, excluded))),
        LocalRequest::Bindings { .. } => binding_view(path, &key),
        LocalRequest::SaveBindings {
            revision, enabled, ..
        } => {
            let changes = parse_changes(enabled)?;
            bindings::apply(path, &revision, &changes)?;
            binding_view(path, &key)
        }
    })
}

fn parse_changes(enabled: BTreeMap<String, bool>) -> Result<BTreeMap<u64, bool>, String> {
    if enabled.is_empty() || enabled.len() > 512 {
        return Err(INVALID.into());
    }
    enabled
        .into_iter()
        .map(|(key, value)| {
            let id = key.parse::<u64>().map_err(|_| INVALID)?;
            if id.to_string() != key {
                return Err(INVALID.into());
            }
            Ok((id, value))
        })
        .collect()
}

fn binding_view(config: &Path, account: &str) -> Result<Value, String> {
    let (revision, _, current) = read(config)?;
    let rows = crate::trigger_preview::web_rows(&current);
    Ok(json!({"accountKey":account, "revision":revision, "rows":rows}))
}

pub(crate) fn web_editable(binding: &settings::Binding) -> bool {
    matches!(
        &binding.action,
        ActionSpec::Notification
            | ActionSpec::ShowPanel
            | ActionSpec::ShowSearch
            | ActionSpec::ShowWheel(_)
    ) || editable_action(&binding.action)
}

// 只有简单按键和内置、无参数的 EaClip 菜单可由网页直接指定。
fn editable(action: &Value) -> bool {
    if !matches!(action["kind"].as_str(), Some("plugin" | "send_shortcut")) {
        return false;
    }
    serde_json::from_value::<ActionSpec>(action.clone())
        .is_ok_and(|action| editable_action(&action))
}

fn editable_action(action: &ActionSpec) -> bool {
    match action {
        ActionSpec::SendShortcut(shortcut) => {
            shortcut.timing.is_default() && shortcut.validate().is_ok()
        }
        ActionSpec::Plugin(reference) => matches!(
            Verb::from_reference(reference),
            Some(
                Verb::ClipToggle
                    | Verb::ClipShow
                    | Verb::SearchToggle
                    | Verb::FileMenu
                    | Verb::ClipboardMenu
                    | Verb::WindowMenu
                    | Verb::TextMenu
                    | Verb::SearchClipboard
            )
        ),
        _ => false,
    }
}

struct LocalAction {
    wheel: String,
    process: String,
    scene: Option<String>,
    action: Value,
}

fn visit_slots(
    file: &mut Value,
    mut visit: impl FnMut(&str, &str, &mut Value) -> Result<(), String>,
) -> Result<(), String> {
    for wheel in file["wheels"].as_array_mut().ok_or(INVALID)? {
        let id = wheel["id"].as_str().ok_or(INVALID)?.to_owned();
        for slot in wheel["slots"].as_array_mut().ok_or(INVALID)? {
            visit(&id, "", slot)?;
        }
        if let Some(apps) = wheel.get_mut("app_overrides") {
            for app in apps.as_array_mut().ok_or(INVALID)? {
                let process = app["process"].as_str().ok_or(INVALID)?.to_owned();
                for slot in app["slots"].as_array_mut().ok_or(INVALID)? {
                    visit(&id, &process, slot)?;
                }
            }
        }
    }
    Ok(())
}

fn project(wheels: &Wheels) -> Result<(Value, Vec<LocalAction>), String> {
    let mut file =
        json!({"version":8,"wheels":serde_json::to_value(&wheels.wheels).map_err(|_|INVALID)?});
    let mut references = Vec::new();
    visit_slots(&mut file, |wheel, process, slot| {
        if !editable(&slot["action"]) {
            let action = slot["action"].take();
            slot["action"] = json!({"kind":"desktop_reference","category":action["kind"],"index":references.len()});
            references.push(LocalAction {
                wheel: wheel.to_owned(),
                process: process.to_owned(),
                scene: slot["scene"].as_str().map(str::to_owned),
                action,
            });
        }
        Ok(())
    })?;
    Ok((file, references))
}

fn restore(mut file: Value, old: &Wheels, references: &[LocalAction]) -> Result<Wheels, String> {
    // 仅按本次打开的原始动作还原；不能注入程序、参数或将受限命令挪到其他已有应用。
    visit_slots(&mut file, |wheel, process, slot| {
        let action = &slot["action"];
        if action["kind"] == "desktop_reference" {
            let index = action["index"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(INVALID)?;
            let item = references.get(index).ok_or(INVALID)?;
            let new_app = !process.is_empty()
                && old
                    .wheels
                    .iter()
                    .find(|w| w.id == wheel)
                    .is_some_and(|w| w.override_for_process(Some(process)).is_none());
            if item.wheel != wheel
                || (item.process != process && !new_app)
                || item
                    .scene
                    .as_deref()
                    .is_some_and(|s| slot["scene"].as_str() != Some(s))
            {
                return Err("本机动作的轮盘、应用或场景不匹配。".into());
            }
            slot["action"] = item.action.clone();
        } else if !editable(action) {
            return Err("网页只能新增快捷键和内置菜单，不能写入程序或脚本。".into());
        }
        Ok(())
    })?;
    let next =
        Wheels::decode(&file.to_string()).map_err(|_| "轮盘格式或动作无效，请检查位置与名称。")?;
    if next.wheels.len() != old.wheels.len() {
        return Err(INVALID.into());
    }
    for (w, before) in next.wheels.iter().zip(&old.wheels) {
        if w.id != before.id
            || w.name != before.name
            || w.accent != before.accent
            || w.app_overrides.len() < before.app_overrides.len()
            || w.app_overrides
                .iter()
                .zip(&before.app_overrides)
                .any(|(a, b)| a.process != b.process)
        {
            return Err("本机轮盘标识或原有应用布局发生变化，请重新载入。".into());
        }
    }
    Ok(next)
}

fn revision(config: &Path) -> Result<String, String> {
    let mut digest = Sha256::new();
    for file in [config.to_owned(), config.with_file_name("wheels.json")] {
        match std::fs::read(file) {
            Ok(bytes) => {
                digest.update([1]);
                digest.update(Sha256::digest(bytes));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => digest.update([0]),
            Err(_) => return Err("无法读取本机配置版本。".into()),
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn check_paths(config: &Path) -> Result<(), String> {
    for path in [config, &config.with_file_name("wheels.json")] {
        crate::script_runtime::check_local_path(path).map_err(|_| BUSY)?;
        let lock = settings::config_lock_path(path).map_err(|_| BUSY)?;
        crate::script_runtime::check_local_path(&lock).map_err(|_| BUSY)?;
    }
    Ok(())
}

// 与首页提交方案、桌面重载使用相同锁序。整个版本核验和写入过程共用这些锁。
fn edit_bindings<T>(
    config: &Path,
    base: &str,
    update: impl FnOnce(&std::fs::File) -> Result<T, String>,
) -> Result<T, String> {
    let _proposal = settings::reflex::wheel_routes::lock_without_proposal(config)
        .map_err(|_| "请先在本机处理待确认方案，或稍后重试。")?;
    check_paths(config)?;
    let bindings_lock = settings::lock_config(config, "热键").map_err(|_| BUSY)?;
    let _wheels_lock =
        settings::lock_config(&config.with_file_name("wheels.json"), "轮盘").map_err(|_| BUSY)?;
    if revision(config)? != base {
        return Err(STALE.into());
    }
    update(&bindings_lock)
}

fn read(config: &Path) -> Result<(String, Wheels, settings::TriggerConfiguration), String> {
    check_paths(config)?;
    settings::read_config_pair(config, || {
        Ok((
            revision(config)?,
            Wheels::load(config)?,
            settings::load_trigger_configuration(config, true)?,
        ))
    })
    .map_err(|_| "无法载入日常配置，可能正在保存，请稍后重试。".into())
}

fn workspace(config: &Path, account: &str, edit: Option<(String, Value)>) -> Result<Value, String> {
    let (mut rev, wheels, current) = read(config)?;
    let (mut view, references) = project(&wheels)?;
    let mut portable = sync_client::portable_slots(&wheels);
    if let Some((base, file)) = edit {
        let _proposal = settings::reflex::wheel_routes::lock_without_proposal(config)
            .map_err(|_| "请先在本机处理待确认方案，或稍后重试。")?;
        if base != rev {
            return Err(STALE.into());
        }
        let next = restore(file, &wheels, &references)?;
        for wheel in &next.wheels {
            crate::wheel_scenes::check_wheel(wheel, &current.scenes)
                .map_err(|_| "本机轮盘场景有冲突，请检查后再保存。")?;
        }
        if next != wheels {
            next.save_layout_copy_checked(
                config,
                &wheels,
                &current.scenes,
                &current.bindings,
                &current.excluded_applications,
            )
            .map_err(|_| "本机布局未能保存，请核对是否已在别处修改或存在未处理的变更。")?;
            let (fresh, stored, _) = read(config)?;
            rev = fresh;
            view = project(&stored)?.0;
            portable = sync_client::portable_slots(&stored);
        }
    }
    Ok(json!({"accountKey":account,"revision":rev,"file":view,"portable":portable}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::WheelApplicationOverride;

    #[test]
    fn binding_ids_are_canonical_strings_and_edits_are_strict() {
        assert!(
            !parse_changes(BTreeMap::from([(u64::MAX.to_string(), false)])).unwrap()[&u64::MAX]
        );
        for bad in ["-1", "+1", "01", "18446744073709551616"] {
            assert!(parse_changes(BTreeMap::from([(bad.to_string(), true)])).is_err());
        }
        for extra in [
            json!({"command":"x"}),
            json!({"rows":[]}),
            json!({"enabled":{"1":1}}),
        ] {
            let mut request = json!({"op":"saveBindings","accountKey":"key","revision":"rev","enabled":{"1":false}});
            request
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(serde_json::from_value::<LocalRequest>(request).is_err());
        }
    }

    #[test]
    fn opaque_actions_are_references_only_and_cannot_move_between_apps() {
        let mut original = Wheels::default();
        let wheel = &mut original.wheels[0];
        wheel.slots[0].action = ActionSpec::EditWheel {};
        wheel.app_overrides.push(WheelApplicationOverride {
            process: "chrome.exe".into(),
            slots: wheel.slots.clone(),
        });
        let (mut view, references) = project(&original).unwrap();
        let source = view["wheels"][0]["slots"][0]["action"].clone();
        assert_eq!(source["kind"], "desktop_reference");
        assert_eq!(source.as_object().unwrap().len(), 3);
        assert_eq!(
            restore(view.clone(), &original, &references).unwrap(),
            original
        );
        view["wheels"][0]["app_overrides"][0]["slots"][0]["action"] = source;
        assert!(restore(view, &original, &references).is_err());
    }

    #[test]
    fn only_explicit_shortcuts_and_parameterless_menus_can_be_added() {
        let original = Wheels::default();
        let (mut file, refs) = project(&original).unwrap();
        for forged in [
            json!({"kind":"command","program":"example"}),
            json!({"kind":"edit_wheel"}),
            json!({"kind":"desktop_reference","index":12}),
            json!({"kind":"plugin","pluginId":"eaclip","actionId":"file-menu","actionVersion":1,"parameters":{"key":4}}),
            json!({"kind":"send_shortcut","keys":[162,163,65]}),
        ] {
            file["wheels"][0]["slots"][0]["action"] = forged;
            assert!(restore(file.clone(), &original, &refs).is_err());
        }
        file["wheels"][0]["slots"][0]["action"] = json!({"kind":"plugin","pluginId":"eaclip","actionId":"file-menu","actionVersion":1,"parameters":{}});
        let result = restore(file, &original, &refs).unwrap();
        assert!(matches!(
            result.wheels[0].slots[0].action,
            ActionSpec::Plugin(_)
        ));
    }

    #[test]
    fn isolated_wheel_save_checks_revision_and_preserves_bindings() {
        let dir = std::env::temp_dir().join(format!("reflex-web-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let config = dir.join("bindings.json");
        let bytes = br#"{"version":25,"bindings":[]}"#;
        std::fs::write(&config, bytes).unwrap();
        let start = workspace(&config, "device", None).unwrap();
        let base = start["revision"].as_str().unwrap().to_owned();
        let mut file = start["file"].clone();
        file["wheels"][0]["slots"][0]["label"] = json!("更名");
        let saved = workspace(&config, "device", Some((base.clone(), file))).unwrap();
        assert_ne!(saved["revision"], start["revision"]);
        assert_eq!(saved["accountKey"], "device");
        assert_eq!(
            workspace(&config, "device", Some((base, start["file"].clone()))).unwrap_err(),
            STALE
        );
        assert_eq!(
            Wheels::load(&config).unwrap().wheels[0].slots[0].label,
            "更名"
        );
        assert_eq!(std::fs::read(&config).unwrap(), bytes);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
