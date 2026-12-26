//! Alinko 私有插件库。由界面的后台任务调用，登录凭据与账号同步相互独立。
use crate::{script_runtime::check_local_path, settings, sync_client::credentials};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use omnitrigger_actions::ActionCall;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

mod api;
mod package;
#[cfg(all(test, windows))]
mod tests;
pub(super) use package::verify;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Plugin {
    #[serde(deserialize_with = "api::canonical_id")]
    pub id: Uuid,
    pub title: String,
    pub version: u32,
    updated_at: i64,
    #[serde(skip)]
    pub installed: Option<u32>,
    #[serde(skip)]
    pub local_issue: Option<String>,
}

impl Plugin {
    pub fn call(&self) -> ActionCall {
        ActionCall {
            package_id: format!("alinko.cloud-{}", self.id),
            action_id: "run".into(),
            action_version: 1,
            input: serde_json::json!({}),
        }
    }
}

#[derive(Clone)]
pub(super) struct Pairing {
    pub url: String,
    pub code: String,
    pub expires: Instant,
    token: [u8; 32],
    cancelled: Arc<Mutex<bool>>,
}

fn key(config: &Path) -> Result<String, String> {
    let config = std::path::absolute(config).map_err(|e| e.to_string())?;
    check_local_path(&config)?;
    let profile = config.parent().ok_or("找不到当前配置目录。")?;
    let path = profile.canonicalize().map_err(|e| e.to_string())?;
    let hash = Sha256::digest(path.to_str().ok_or("无法识别配置路径。")?.to_lowercase());
    Ok(format!("OmniTrigger.CloudPlugins/{hash:x}"))
}

fn read(config: &Path) -> Result<Option<[u8; 32]>, String> {
    let config = std::path::absolute(config).map_err(|e| e.to_string())?;
    let profile = config.parent().ok_or("找不到当前配置目录。")?;
    check_local_path(profile)?;
    if !profile.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    Ok(credentials::read(&key(&config)?)?
        .and_then(|text| URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()))
}

fn lock(config: &Path) -> Result<std::fs::File, String> {
    let path = config.with_file_name("cloud-plugins");
    check_local_path(&settings::config_lock_path(&path)?)?;
    settings::lock_config(&path, "插件库")
}

pub(super) fn current(config: &Path) -> Result<bool, String> {
    Ok(read(config)?.is_some())
}

pub(super) fn begin() -> Result<Pairing, String> {
    let mut token = [0; 32];
    getrandom::fill(&mut token).map_err(|_| "无法生成连接凭据。")?;
    let expires = Instant::now() + Duration::from_secs(300);
    let id = api::init(&token)?;
    Ok(Pairing {
        url: format!("https://alinko.cc/reflex?mode=plugin&connect={id}"),
        code: id.to_string()[..8].to_owned(),
        expires,
        token,
        cancelled: Arc::new(Mutex::new(false)),
    })
}

pub(super) fn poll(config: &Path, pairing: &Pairing) -> Result<Option<Vec<Plugin>>, String> {
    let Some(plugins) = api::list(&pairing.token).map_err(|e| e.message())? else {
        return Ok(None);
    };
    {
        let cancelled = pairing.cancelled.lock().map_err(|_| "连接已取消。")?;
        if *cancelled || Instant::now() >= pairing.expires {
            return Err("连接已取消或已过期。".into());
        }
        let _lock = lock(config)?;
        if read(config)?.is_some_and(|token| token != pairing.token) {
            return Err("当前配置已连接其他插件库，请刷新。".into());
        }
        credentials::write(&key(config)?, &URL_SAFE_NO_PAD.encode(pairing.token))?;
    }
    Ok(Some(package::with_status(config, plugins)))
}

pub(super) fn cancel(config: &Path, pairing: &Pairing) {
    if let Ok(mut cancelled) = pairing.cancelled.lock() {
        *cancelled = true;
        let _ = forget(config, &pairing.token);
    }
    let _ = api::revoke(&pairing.token);
}

fn forget(config: &Path, token: &[u8; 32]) -> Result<(), String> {
    let _lock = lock(config)?;
    if read(config)?.as_ref() == Some(token) {
        credentials::remove(&key(config)?)?;
    }
    Ok(())
}

pub(super) fn disconnect(config: &Path) -> Result<bool, String> {
    let Some(token) = read(config)? else {
        return Ok(true);
    };
    forget(config, &token)?;
    Ok(api::revoke(&token))
}

fn connected<T>(
    config: &Path,
    request: impl FnOnce(&[u8; 32]) -> Result<T, api::Error>,
) -> Result<T, String> {
    let token = read(config)?.ok_or("请先连接 Alinko 插件库。")?;
    match request(&token) {
        Ok(reply) => {
            let _lock = lock(config)?;
            if read(config)? != Some(token) {
                return Err("连接已更改，请刷新插件库。".into());
            }
            Ok(reply)
        }
        Err(err) => {
            if matches!(err, api::Error::Unauthorized) {
                forget(config, &token)?;
            }
            Err(err.message())
        }
    }
}

pub(super) fn list(config: &Path) -> Result<Vec<Plugin>, String> {
    let plugins = connected(config, api::list)?.ok_or("请在浏览器中确认连接。")?;
    Ok(package::with_status(config, plugins))
}

pub(super) fn install(config: &Path, plugin: &Plugin) -> Result<(), String> {
    let download = connected(config, |token| api::get(token, plugin))?;
    package::install(config, plugin, &download)
}
