//! 账号状态与三方对账。工作线程只读写当前配置档的受支持字段。
mod api;
pub(super) mod credentials;
mod loopback;
mod progress;
mod projection;
#[cfg(all(test, windows))]
mod tests;
pub(super) mod web;
mod wheel_projection;
mod wheel_sync;

use self::api::{Api, Error as ApiError, Save};
use crate::{appearance, settings};
use omnitrigger_sync::{
    reconcile, Account, Collection, Commit, Conflict, ConflictChoice, Snapshot, WorkspaceData,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Link {
    pub endpoint: String,
    pub account: Account,
    pub enabled: bool,
    #[serde(default)]
    pub gestures: bool,
    #[serde(default)]
    pub wheels: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SyncScope {
    Basic,
    Gestures,
    Wheels,
}

pub(super) struct Pairing {
    api: Api,
    token: String,
    pub url: url::Url,
    callback: Option<loopback::Loopback>,
    expires: Instant,
}

impl Pairing {
    pub fn is_desktop(&self) -> bool {
        self.callback.is_some()
    }

    pub fn cancel(self: std::sync::Arc<Self>) {
        // 先释放回调端口，再等待服务器撤销。
        let api = self.api.clone();
        let token = self.token.clone();
        drop(self);
        let _ = api.revoke(&token);
    }
}

#[derive(Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Journal {
    active: Option<Link>,
    devices: BTreeMap<String, Device>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Device {
    baseline: Option<Snapshot>,
    ids: BTreeMap<u64, Uuid>,
}

const MISSING_BINDINGS: &str = "找不到原触发器配置。请先恢复文件或在本机明确保存新的配置，再同步。";

impl Device {
    fn check_files(&self, config: &Path, local: &WorkspaceData) -> Result<(), String> {
        let Some(previous) = &self.baseline else {
            return Ok(());
        };
        let base = &previous.data;
        // 初次运行时内置配置可能没有文件。仅当缺失会被当成一次修改时暂停。
        if (local.triggers != base.triggers
            || (base.excluded_applications.is_some()
                && local.excluded_applications != base.excluded_applications))
            && !config.try_exists().map_err(|e| e.to_string())?
        {
            return Err(MISSING_BINDINGS.into());
        }
        if base.theme.is_some()
            && local.theme != base.theme
            && !appearance::path_for(config)
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err("找不到原主题配置。请先恢复文件或在本机重新保存主题，再同步。".into());
        }
        Ok(())
    }

    fn check_version(&self, remote: &Snapshot) -> Result<(), String> {
        if self.baseline.as_ref().is_some_and(|base| {
            base.revision > remote.revision
                || (base.revision == remote.revision && base.data != remote.data)
        }) {
            return Err("云端版本与上次同步记录不一致，请检查服务端的数据恢复状态。".into());
        }
        Ok(())
    }

    // 检查进度和执行同步共用首次关联、编号分配和缺失文件的解释。
    // 只有同步执行方可以将本次生成的编号写回设备记录。
    fn project(
        &self,
        config: &Path,
        theme: appearance::Mode,
        configuration: &settings::TriggerConfiguration,
        remote: &Snapshot,
        collection: Collection,
    ) -> Result<(WorkspaceData, BTreeMap<u64, Uuid>), String> {
        self.check_version(remote)?;
        let empty = WorkspaceData::default();
        let base = self.baseline.as_ref().map_or(&empty, |last| &last.data);
        let mut ids = self.ids.clone();
        let mut local = projection::extract(
            theme,
            configuration,
            &mut ids,
            base,
            &remote.data,
            collection,
        );
        if self.baseline.is_none() && remote.revision > 0 {
            // 没有配置文件时，应用内置的默认值并非此设备保存的修改。
            if !appearance::path_for(config)
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                local.theme = remote.data.theme;
            }
            if !config.try_exists().map_err(|e| e.to_string())? {
                local.excluded_applications = remote.data.excluded_applications.clone();
                local.triggers = remote.data.triggers.clone();
            }
        }
        self.check_files(config, &local)?;
        Ok((local, ids))
    }
}

#[derive(Clone)]
pub(super) enum Review {
    Triggers(TriggerReview),
    Wheels(wheel_sync::WheelReview),
}

impl Review {
    pub fn count(&self) -> usize {
        match self {
            Self::Triggers(review) => review.conflicts.len(),
            Self::Wheels(review) => review.conflicts.len(),
        }
    }

    pub fn details(&self) -> Vec<String> {
        match self {
            Self::Triggers(review) => review.details().collect(),
            Self::Wheels(review) => review.conflicts.iter().take(6).cloned().collect(),
        }
    }
}

#[derive(Clone)]
pub(super) struct TriggerReview {
    conflicts: Vec<Conflict>,
    collection: Collection,
    local: WorkspaceData,
    remote: Snapshot,
}

impl TriggerReview {
    fn details(&self) -> impl Iterator<Item = String> + '_ {
        self.conflicts
            .iter()
            .take(6)
            .map(|conflict| match conflict {
                Conflict::Theme => {
                    let label = |value| match value {
                        Some(omnitrigger_sync::Theme::System) => "跟随系统",
                        Some(omnitrigger_sync::Theme::Light) => "浅色",
                        Some(omnitrigger_sync::Theme::Dark) => "深色",
                        None => "未设置",
                    };
                    format!(
                        "颜色主题 · 本机 {} · 云端 {}",
                        label(self.local.theme),
                        label(self.remote.data.theme),
                    )
                }
                Conflict::ExcludedApplications => format!(
                    "全局触发器黑名单 · 本机 {} · 云端 {}",
                    names_preview(self.local.excluded_applications.as_deref()),
                    names_preview(self.remote.data.excluded_applications.as_deref()),
                ),
                Conflict::Trigger(id) => {
                    let local = self.local.triggers.get(id);
                    let remote = self.remote.data.triggers.get(id);
                    let label = match self.collection {
                        Collection::Basic => "触发器",
                        Collection::Gestures
                            if local
                                .zip(remote)
                                .is_some_and(|(a, b)| a.activation != b.activation) =>
                        {
                            "手势轨迹或起笔按键不同"
                        }
                        Collection::Gestures => "手势",
                    };
                    format!(
                        "{label} · 本机 {} · 云端 {}",
                        projection::describe(local),
                        projection::describe(remote)
                    )
                }
            })
    }
}

fn names_preview(names: Option<&[String]>) -> String {
    let names = names.unwrap_or_default();
    if names.is_empty() {
        return "空名单".into();
    }
    let mut preview = names
        .iter()
        .take(3)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("、");
    if names.len() > 3 {
        preview.push_str(&format!("等 {} 项", names.len()));
    }
    preview
}

pub(super) enum SyncResult {
    Updated,
    Conflict(Review),
}

#[derive(Default)]
pub(super) struct Changes {
    pub configuration: bool,
    pub theme: bool,
}

pub(super) struct SyncReport {
    pub changes: Changes,
    pub result: Result<SyncResult, Error>,
}

#[derive(Debug)]
pub(super) enum Error {
    SignedOut,
    PairExpired,
    Failed(String),
}

impl Error {
    pub fn message(&self) -> &str {
        match self {
            Self::SignedOut => "账号会话已到期，请重新连接。",
            Self::PairExpired => "连接请求已到期，请重新连接。",
            Self::Failed(message) => message,
        }
    }
}

impl From<ApiError> for Error {
    fn from(error: ApiError) -> Self {
        if matches!(error, ApiError::Unauthorized) {
            Self::SignedOut
        } else {
            Self::Failed(error.message())
        }
    }
}

impl From<String> for Error {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

fn journal_path(config: &Path) -> PathBuf {
    config.with_file_name("account-sync.json")
}

impl Journal {
    fn read(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => crate::local_files::parse_config_json_bytes(&bytes)
                .map_err(|error| format!("账号同步记录无效：{error}")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("无法读取账号同步记录：{error}")),
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        settings::atomic_write(path, &bytes)
            .map_err(|error| format!("无法保存账号同步记录：{error}"))
    }
}

fn account_key(link: &Link) -> String {
    format!("{}|{}", link.endpoint, link.account.id)
}

fn credential_key(config: &Path, link: &Link) -> Result<String, String> {
    let parent = config.parent().ok_or("配置目录无效。")?;
    let directory = parent
        .canonicalize()
        .map_err(|error| format!("无法定位账号同步配置目录：{error}"))?;
    let bytes = format!(
        "{}\n{}",
        directory.to_string_lossy().to_lowercase(),
        account_key(link)
    );
    Ok(format!("OmniTrigger.Sync/{:x}", Sha256::digest(bytes)))
}

pub(super) fn current(config: &Path) -> Result<Option<Link>, String> {
    let journal = Journal::read(&journal_path(config))?;
    let Some(link) = journal.active else {
        return Ok(None);
    };
    if credentials::read(&credential_key(config, &link)?)?.is_none() {
        return Ok(None);
    }
    Ok(Some(link))
}

pub(super) fn begin(endpoint: &str) -> Result<Pairing, Error> {
    Ok(Api::new(endpoint)?.pair()?)
}

pub(super) fn finish(config: &Path, pairing: &Pairing) -> Result<Option<Link>, Error> {
    if Instant::now() >= pairing.expires {
        return Err(Error::PairExpired);
    }
    if let Some(callback) = &pairing.callback {
        let Some((stream, grant)) = callback.receive()? else {
            return Ok(None);
        };
        let result = pairing
            .api
            .complete_desktop(&pairing.token, grant)
            .map_err(Error::from)
            .and_then(|account| save_session(config, pairing, account));
        loopback::respond(stream, result.is_ok());
        return result.map(Some);
    }
    match pairing.api.account(&pairing.token) {
        Ok(account) => save_session(config, pairing, account).map(Some),
        Err(ApiError::Unauthorized) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn save_session(config: &Path, pairing: &Pairing, account: Account) -> Result<Link, Error> {
    if account.id.is_nil() || account.name.is_empty() {
        return Err(ApiError::InvalidResponse.into());
    }
    let path = journal_path(config);
    let _lock = settings::lock_config(&path, "账号同步")?;
    let mut journal = Journal::read(&path)?;
    let mut link = Link {
        endpoint: pairing.api.origin().into(),
        account,
        enabled: false,
        gestures: false,
        wheels: false,
    };
    // 重新配对同一账号时沿用它先前明确开启的同步状态。
    if let Some(previous) = &journal.active {
        if account_key(previous) == account_key(&link) {
            link.enabled = previous.enabled;
            link.gestures = previous.gestures;
            link.wheels = previous.wheels;
        }
    }
    let key = credential_key(config, &link)?;
    let before = credentials::read(&key)?;
    credentials::write(&key, &pairing.token)?;
    journal.active = Some(link.clone());
    if let Err(error) = journal.save(&path) {
        if let Some(previous) = before {
            let _ = credentials::write(&key, &previous);
        } else {
            let _ = credentials::remove(&key);
        }
        return Err(error.into());
    }
    Ok(link)
}

pub(super) fn disconnect(config: &Path, link: &Link) -> Result<bool, Error> {
    let path = journal_path(config);
    let guard = settings::lock_config(&path, "账号同步")?;
    let mut journal = Journal::read(&path)?;
    if journal.active.as_ref() != Some(link) {
        return Err(Error::SignedOut);
    }
    let key = credential_key(config, link)?;
    let token = credentials::read(&key)?;
    journal.active = None;
    journal.save(&path)?;
    if let Err(error) = credentials::remove(&key) {
        journal.active = Some(link.clone());
        let _ = journal.save(&path);
        return Err(error.into());
    }
    drop(guard);
    Ok(token.is_none_or(|token| {
        Api::new(&link.endpoint)
            .and_then(|api| api.revoke(&token))
            .is_ok()
    }))
}

pub(super) fn is_portable_gesture(binding: &settings::Binding) -> bool {
    projection::is_portable_gesture(binding)
}

pub(super) fn portable_slots(wheels: &crate::wheels::Wheels) -> Vec<bool> {
    wheel_projection::portable_slots(wheels)
}

pub(super) fn set_collection(
    config: &Path,
    link: &Link,
    scope: SyncScope,
    enabled: bool,
) -> Result<Link, Error> {
    let path = journal_path(config);
    let _lock = settings::lock_config(&path, "账号同步")?;
    let mut journal = Journal::read(&path)?;
    if journal.active.as_ref() != Some(link) {
        return Err(Error::SignedOut);
    }
    let mut updated = link.clone();
    if enabled && scope != SyncScope::Basic {
        if !link.enabled {
            return Err("请先开启账号同步。".to_owned().into());
        }
        // 先核对账号和服务能力，未确认支持的接口不接收本机数据。
        let token = credentials::read(&credential_key(config, link)?)?.ok_or(Error::SignedOut)?;
        let api = Api::new(&link.endpoint)?;
        if api.account(&token)?.id != link.account.id {
            return Err(Error::SignedOut);
        }
        if scope == SyncScope::Wheels {
            api.wheels(&token)?;
        } else {
            api.workspace(&token, Collection::Gestures)?;
        }
    }
    match scope {
        SyncScope::Basic => updated.enabled = enabled,
        SyncScope::Gestures => updated.gestures = enabled,
        SyncScope::Wheels => updated.wheels = enabled,
    }
    journal.active = Some(updated.clone());
    journal.save(&path)?;
    Ok(updated)
}

pub(super) fn sync(
    config: &Path,
    link: &Link,
    choice: Option<(Review, ConflictChoice)>,
) -> SyncReport {
    let mut changes = Changes::default();
    let result = synchronize(config, link, choice, &mut changes);
    SyncReport { changes, result }
}

fn synchronize(
    config: &Path,
    link: &Link,
    choice: Option<(Review, ConflictChoice)>,
    changes: &mut Changes,
) -> Result<SyncResult, Error> {
    let path = journal_path(config);
    let _lock = settings::lock_config(&path, "账号同步")?;
    let journal = Journal::read(&path)?;
    if !link.enabled || journal.active.as_ref() != Some(link) {
        return Err(Error::SignedOut);
    }
    let token = credentials::read(&credential_key(config, link)?)?.ok_or(Error::SignedOut)?;
    let api = Api::new(&link.endpoint)?;
    if (link.gestures || link.wheels) && api.account(&token)?.id != link.account.id {
        return Err(Error::SignedOut);
    }
    if link.gestures && !config.try_exists().map_err(|e| e.to_string())? {
        // 基础同步可能先创建新文件。已同步的手势不能因此被视为明确删除。
        let previous = Journal::read(&config.with_file_name("account-gestures.json"))?;
        if previous
            .devices
            .get(&account_key(link))
            .and_then(|device| device.baseline.as_ref())
            .is_some_and(|base| !base.data.triggers.is_empty())
        {
            return Err(MISSING_BINDINGS.to_owned().into());
        }
    }
    for collection in [Collection::Basic, Collection::Gestures] {
        if collection == Collection::Gestures && !link.gestures {
            break;
        }
        let selected = match &choice {
            Some((Review::Triggers(review), selected)) if review.collection == collection => {
                Some((review, *selected))
            }
            _ => None,
        };
        let result = sync_collection(config, link, &api, &token, collection, selected, changes)?;
        if matches!(result, SyncResult::Conflict(_)) {
            return Ok(result);
        }
    }
    if link.wheels {
        let selected = match &choice {
            Some((Review::Wheels(review), selected)) => Some((review, *selected)),
            _ => None,
        };
        return wheel_sync::sync(config, link, &api, &token, selected, changes);
    }
    Ok(SyncResult::Updated)
}

fn sync_collection(
    config: &Path,
    link: &Link,
    api: &Api,
    token: &str,
    collection: Collection,
    choice: Option<(&TriggerReview, ConflictChoice)>,
    changes: &mut Changes,
) -> Result<SyncResult, Error> {
    // 始终持有账号锁。分开修订和编号表，旧版读取基础同步记录时不会碰到新动作。
    let path = match collection {
        Collection::Basic => journal_path(config),
        Collection::Gestures => config.with_file_name("account-gestures.json"),
    };
    let mut journal = Journal::read(&path)?;
    let remote = api.workspace(token, collection)?;
    let theme = appearance::load(config)?;
    let configuration = settings::load_trigger_configuration(config, true)?;
    let key = account_key(link);
    let device = journal.devices.entry(key.clone()).or_default();
    let (local, ids) = device.project(config, theme, &configuration, &remote, collection)?;
    let empty = WorkspaceData::default();
    let base = device.baseline.as_ref().map_or(&empty, |last| &last.data);
    let selected = choice.and_then(|(review, selected)| {
        (review.remote == remote && review.local == local).then_some(selected)
    });
    let merge = reconcile(base, &local, &remote.data, selected);
    // 多条轨迹都近似同一个模板时不能选定关联。修正轨迹后应能重新按内容匹配。
    let review_needed = selected.is_none() && !merge.conflicts.is_empty();
    if !review_needed {
        collection.validate(&merge.data).map_err(str::to_owned)?;
    }
    // 先持久化本机生成的编号。传输重试、首次关联和冲突复查须沿用相同的标识。
    if device.ids != ids {
        device.ids = ids.clone();
        journal.save(&path)?;
    }
    if review_needed {
        return Ok(SyncResult::Conflict(Review::Triggers(TriggerReview {
            collection,
            conflicts: merge.conflicts,
            local,
            remote,
        })));
    }
    let plan = projection::plan(&configuration, theme, &ids, &merge.data, collection)?;
    // 通过修订比较才接受上传；设备在查看冲突期间不能覆盖另一端的新修改。
    let saved = if merge.data == remote.data {
        remote
    } else {
        match api.commit(
            token,
            Commit {
                base_revision: remote.revision,
                data: merge.data.clone(),
            },
            collection,
        )? {
            Save::Applied(saved)
                if saved.data == merge.data && saved.revision > remote.revision =>
            {
                saved
            }
            Save::Applied(_) => return Err(ApiError::InvalidResponse.into()),
            Save::Stale(newer) => {
                let base = journal.devices[&key]
                    .baseline
                    .as_ref()
                    .map_or(&empty, |last| &last.data);
                let pending = reconcile(base, &local, &newer.data, None);
                if pending.conflicts.is_empty() {
                    return Err("云端有新的修改，将在下次同步时合并。".to_owned().into());
                }
                return Ok(SyncResult::Conflict(Review::Triggers(TriggerReview {
                    collection,
                    conflicts: pending.conflicts,
                    local,
                    remote: newer,
                })));
            }
        }
    };
    // 新下载的编号在写入本机绑定前也要持久化，避免进程中断后重复导入。
    let device = journal.devices.get_mut(&key).expect("linked device");
    let before = device.clone();
    device.ids.extend(plan.ids.clone());
    if device.ids != before.ids {
        journal.save(&path)?;
    }
    let final_ids = plan.ids.clone();
    plan.apply(config, &configuration, theme, changes)?;
    let device = journal.devices.get_mut(&key).expect("linked device");
    device.ids = final_ids;
    device.baseline = Some(saved);
    if *device != before {
        journal.save(&path)?;
    }
    Ok(SyncResult::Updated)
}
