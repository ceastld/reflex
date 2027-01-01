//! 本机网页仅编辑设备已授权的云端字段。凭据、服务地址和同步基线留在桌面端。
use super::{
    account_key, credential_key, credentials, current, journal_path, projection, Api, ApiError,
    Device, Journal, Link, Save,
};
use crate::{appearance, settings};
use omnitrigger_core::ExcludedApplications;
use omnitrigger_sync::{
    reconcile, Collection, Commit, Snapshot, Theme, WorkspaceData, ALINKO_ENDPOINT,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};
use uuid::Uuid;

const SIGN_IN: &str = "请在本机 Reflex 的「账号与同步」中重新登录。";
const CHANGED: &str = "本机账号已切换，请刷新后再操作。";
const STALE: &str = "云端已有更新，请刷新后再保存。";
const CONFLICT: &str = "本机与云端存在冲突，请先在 Reflex 的「账号与同步」中处理。";
const LOCAL: &str = "无法核对本机设置，请先在 Reflex 中检查配置。";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Status {},
    Progress {
        #[serde(rename = "accountKey")]
        account_key: String,
    },
    Read {
        #[serde(rename = "accountKey")]
        account_key: String,
    },
    Save(Edit),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    account_key: String,
    revision: String,
    // 允许显式 null，漏传字段不能清除原有主题。
    #[serde(deserialize_with = "Option::<Theme>::deserialize")]
    theme: Option<Theme>,
    excluded: Vec<String>,
    enabled: BTreeMap<String, bool>,
}

fn public_key(link: &Link) -> String {
    format!("{:x}", Sha256::digest(account_key(link).as_bytes()))
}

fn status(link: &Link) -> Value {
    json!({
        "state": if link.enabled { "enabled" } else { "paused" },
        "accountKey": public_key(link),
        "gestureSync": link.gestures,
        "wheelSync": link.wheels,
        "name": link.account.name,
        "service": if link.endpoint == ALINKO_ENDPOINT { "Alinko" } else { "自建服务" },
    })
}

fn view(link: &Link, snapshot: &Snapshot) -> Value {
    let mut response = status(link);
    response["revision"] = json!(snapshot.revision.to_string());
    response["theme"] = json!(snapshot.data.theme);
    response["excluded"] = json!(snapshot.data.excluded_applications);
    response["triggers"] = Value::Array(
        snapshot
            .data
            .triggers
            .iter()
            .map(|(id, trigger)| {
                let action = projection::action_label(trigger.action);
                json!({
                    "id": id,
                    "title": omnitrigger_windows::format_trigger(&trigger.spec(0)),
                    "message": trigger.message,
                    "enabled": trigger.enabled,
                    "action": action,
                })
            })
            .collect(),
    );
    response
}

fn api_error(error: ApiError) -> String {
    error.message()
}

fn with_session<T>(
    config: &Path,
    key: &str,
    task: impl FnOnce(&Link, &Api, &str, &Device) -> Result<T, String>,
) -> Result<T, String> {
    let path = journal_path(config);
    if !path.try_exists().map_err(|_| LOCAL)? {
        return Err(SIGN_IN.into());
    }
    // 与设备同步、暂停、切换账号和退出共用一把锁，直到本次读写完成。
    let _lock = settings::lock_config(&path, "账号同步")?;
    let journal = Journal::read(&path).map_err(|_| LOCAL)?;
    let link = journal.active.as_ref().ok_or(SIGN_IN)?;
    if key != public_key(link) {
        return Err(CHANGED.into());
    }
    if !link.enabled {
        return Err("请先在本机 Reflex 中开启账号同步。".into());
    }
    let api = Api::new(&link.endpoint).map_err(api_error)?;
    let token = credentials::read(&credential_key(config, link).map_err(|_| LOCAL)?)
        .map_err(|_| SIGN_IN)?
        .ok_or(SIGN_IN)?;
    let session = api.account(&token).map_err(api_error)?;
    if session.id.is_nil() || session.id != link.account.id {
        return Err(CHANGED.into());
    }
    let device = journal.devices.get(&account_key(link));
    task(link, &api, &token, device.unwrap_or(&Device::default()))
}

pub(crate) fn with_account<T>(
    config: &Path,
    key: &str,
    task: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    with_session(config, key, |_, _, _, _| task())
}

fn edited(remote: &Snapshot, edit: Edit) -> Result<WorkspaceData, String> {
    if edit.revision != remote.revision.to_string() {
        return Err(STALE.into());
    }
    let mut data = remote.data.clone();
    data.theme = edit.theme;
    for (key, enabled) in edit.enabled {
        let id = Uuid::parse_str(&key).map_err(|_| "触发器编号无效。")?;
        if id.to_string() != key {
            return Err("触发器编号格式无效。".into());
        }
        data.triggers.get_mut(&id).ok_or(STALE)?.enabled = enabled;
    }
    // 没有设置名单的账号，只切换触发器时仍保留未设置状态。
    if edit.excluded != data.excluded_applications.as_deref().unwrap_or_default() {
        let names =
            ExcludedApplications::new(edit.excluded).map_err(|_| "全局黑名单包含无效的进程名。")?;
        data.excluded_applications = Some(names.names().to_vec());
    }
    data.validate()?;
    Ok(data)
}

fn checked_merge(
    base: &WorkspaceData,
    local: &WorkspaceData,
    current: &WorkspaceData,
    next: &WorkspaceData,
) -> Result<WorkspaceData, String> {
    // 网页不能通过改回某字段来替用户解决桌面上已有的冲突。
    if next != current && !reconcile(base, local, current, None).conflicts.is_empty() {
        return Err(CONFLICT.into());
    }
    let merged = reconcile(base, local, next, None);
    if !merged.conflicts.is_empty() {
        return Err(CONFLICT.into());
    }
    merged.data.validate()?;
    Ok(merged.data)
}

fn preflight(
    config: &Path,
    device: &Device,
    current: &WorkspaceData,
    next: &WorkspaceData,
) -> Result<(), String> {
    let theme = appearance::load(config).map_err(|_| LOCAL)?;
    let configuration = settings::load_trigger_configuration(config, true).map_err(|_| LOCAL)?;
    let mut ids = device.ids.clone();
    let empty = WorkspaceData::default();
    let base = device.baseline.as_ref().map_or(&empty, |last| &last.data);
    let mut local = projection::extract(
        theme,
        &configuration,
        &mut ids,
        base,
        current,
        Collection::Basic,
    );
    if device.baseline.is_none() {
        // 首次同步前，尚未落盘的内置值不代表用户修改。
        if !appearance::path_for(config)
            .try_exists()
            .map_err(|_| LOCAL)?
        {
            local.theme = None;
        }
        if !config.try_exists().map_err(|_| LOCAL)? {
            local.triggers.clear();
            local.excluded_applications = None;
        }
    }
    device.check_files(config, &local)?;
    let merged = checked_merge(base, &local, current, next)?;
    // 只预演桌面合并。未同步的本机修改不会随网页保存一并上传。
    projection::plan(&configuration, theme, &ids, &merged, Collection::Basic)
        .map_err(|_| CONFLICT)?;
    Ok(())
}

pub(crate) fn handle(config: &Path, input: Value) -> Result<Value, String> {
    let request = serde_json::from_value(input).map_err(|_| "账号请求格式无效，请刷新后重试。")?;
    let (key, edit) = match request {
        Request::Status {} => {
            return Ok(match current(config).map_err(|_| LOCAL)? {
                None => json!({ "state": "signed_out" }),
                Some(link) => status(&link),
            });
        }
        Request::Progress { account_key } => {
            return with_session(config, &account_key, |link, api, token, device| {
                let (basic, gestures, wheels) =
                    super::progress::read(config, link, api, token, device)?;
                Ok(json!({
                    "accountKey": public_key(link),
                    "basic": basic,
                    "gestures": gestures,
                    "wheels": wheels,
                }))
            });
        }
        Request::Read { account_key } => (account_key, None),
        Request::Save(edit) => (edit.account_key.clone(), Some(edit)),
    };
    with_session(config, &key, |link, api, token, device| {
        let remote = api.workspace(token, Collection::Basic).map_err(api_error)?;
        device.check_version(&remote)?;
        let next = match edit {
            Some(edit) => edited(&remote, edit)?,
            None => remote.data.clone(),
        };
        preflight(config, device, &remote.data, &next)?;
        if next == remote.data {
            return Ok(view(link, &remote));
        }
        let commit = Commit {
            base_revision: remote.revision,
            data: next.clone(),
        };
        match api
            .commit(token, commit, Collection::Basic)
            .map_err(api_error)?
        {
            Save::Applied(saved) if saved.data == next && saved.revision > remote.revision => {
                Ok(view(link, &saved))
            }
            Save::Applied(_) => Err(ApiError::InvalidResponse.message()),
            Save::Stale(_) => Err(STALE.into()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnitrigger_sync::{Account, Activation, BuiltInAction, InputButton, Trigger};

    #[cfg(windows)]
    mod roundtrip;

    const ID: Uuid = Uuid::from_u128(1);

    fn snapshot() -> Snapshot {
        let trigger = Trigger {
            held: vec![InputButton::Key(0xa2)],
            activation: Activation::WheelUp,
            message: "快速打开".into(),
            enabled: true,
            action: BuiltInAction::ShowSearch,
        };
        Snapshot {
            revision: u64::MAX - 1,
            data: WorkspaceData {
                theme: Some(Theme::System),
                triggers: [(ID, trigger)].into(),
                ..Default::default()
            },
        }
    }

    fn edit() -> Edit {
        let request = json!({
            "op": "save", "accountKey": "test", "revision": (u64::MAX - 1).to_string(),
            "theme": "dark", "excluded": ["Chrome.EXE"], "enabled": { (ID.to_string()): false },
        });
        let Request::Save(edit) = serde_json::from_value(request).unwrap() else {
            panic!("应解析为网页保存请求");
        };
        edit
    }

    #[test]
    fn save_preserves_bindings_and_never_replaces_the_device_baseline() {
        let remote = snapshot();
        let saved = edited(&remote, edit()).unwrap();
        let mut expected = remote.data.clone();
        expected.theme = Some(Theme::Dark);
        expected.excluded_applications = Some(vec!["chrome".into()]);
        expected.triggers.get_mut(&ID).unwrap().enabled = false;
        assert_eq!(saved, expected);
        assert_eq!(remote, snapshot());
        let unchanged = Edit {
            theme: remote.data.theme,
            excluded: vec![],
            enabled: BTreeMap::new(),
            ..edit()
        };
        assert_eq!(edited(&remote, unchanged).unwrap(), remote.data);
    }

    #[test]
    fn stale_unknown_or_conflicting_edits_do_not_replace_cloud_data() {
        let remote = snapshot();
        let mut change = edit();
        change.revision = "1".into();
        assert_eq!(edited(&remote, change).unwrap_err(), STALE);
        let mut change = edit();
        change.enabled.insert(Uuid::from_u128(2).to_string(), true);
        assert_eq!(edited(&remote, change).unwrap_err(), STALE);
        let base = remote.data;
        let mut local = base.clone();
        local.theme = Some(Theme::Light);
        let mut cloud = base.clone();
        cloud.theme = Some(Theme::Dark);
        // 既要拒绝新冲突，也不能替代已有冲突的桌面确认。
        assert_eq!(
            checked_merge(&base, &local, &base, &cloud).unwrap_err(),
            CONFLICT
        );
        assert_eq!(
            checked_merge(&base, &local, &cloud, &local).unwrap_err(),
            CONFLICT
        );
    }

    #[test]
    fn view_identifies_the_account_without_exposing_its_endpoint_or_numeric_revision() {
        let mut link = Link {
            endpoint: "https://sync.example.invalid/".into(),
            account: Account {
                id: Uuid::from_u128(8),
                name: "示例".into(),
            },
            enabled: true,
            gestures: false,
            wheels: false,
        };
        let value = view(&link, &snapshot());
        assert_eq!(value["gestureSync"], false);
        assert_eq!(value["wheelSync"], false);
        assert_eq!(value["revision"], (u64::MAX - 1).to_string());
        assert_eq!(value["triggers"][0]["title"], "左 Ctrl + 滚轮上滚");
        assert!(!value.to_string().contains(&link.endpoint));
        assert!(!value.to_string().contains(&link.account.id.to_string()));
        link.endpoint = ALINKO_ENDPOINT.into();
        assert_ne!(value["accountKey"], public_key(&link));
    }

    #[test]
    fn only_explicit_fields_can_be_submitted() {
        let mut progress = json!({"op":"progress","accountKey":"test"});
        assert!(serde_json::from_value::<Request>(progress.clone()).is_ok());
        progress["theme"] = json!("dark");
        assert!(serde_json::from_value::<Request>(progress).is_err());
        let mut input = json!({
            "op": "save", "accountKey": "test", "revision": "1", "excluded": [], "enabled": {}
        });
        assert!(serde_json::from_value::<Request>(input.clone()).is_err());
        input["theme"] = Value::Null;
        assert!(serde_json::from_value::<Request>(input.clone()).is_ok());
        input["triggers"] = json!([]);
        assert!(serde_json::from_value::<Request>(input).is_err());
    }
}
