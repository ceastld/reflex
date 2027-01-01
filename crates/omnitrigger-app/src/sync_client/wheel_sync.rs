//! 轮盘和基础配置分开对账。调用方在整个操作期间持有日常档的账号锁。
use super::{
    account_key, progress::Progress, wheel_projection, Api, ApiError, Changes, Error, Link, Review,
    Save, SyncResult,
};
use crate::{settings, wheels::Wheels};
use omnitrigger_sync::{
    wheels::{self, Data, Snapshot},
    ConflictChoice,
};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone)]
pub(crate) struct WheelReview {
    pub(super) conflicts: Vec<String>,
    local: Data,
    remote: Snapshot,
}

type History = BTreeMap<String, Snapshot>;

fn history(path: &Path) -> Result<History, String> {
    match std::fs::read(path) {
        Ok(bytes) => crate::local_files::parse_config_json_bytes(&bytes)
            .map_err(|_| "轮盘同步记录无效，未覆盖本机或云端配置。".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(History::default()),
        Err(_) => Err("无法读取轮盘同步记录。".into()),
    }
}

fn prepare(
    before: &Wheels,
    current: &settings::TriggerConfiguration,
    merged: &Data,
) -> Result<Wheels, String> {
    merged.validate()?;
    let next = wheel_projection::restore(before, merged)?;
    next.validate()?;
    for wheel in &next.wheels {
        crate::wheel_scenes::check_wheel(wheel, &current.scenes)?;
    }
    for (binding, id) in settings::wheel_references(&current.bindings) {
        if before.wheels.iter().any(|w| w.id == id) && !next.wheels.iter().any(|w| w.id == id) {
            return Err(format!(
                "触发器 #{binding} 仍在使用轮盘「{id}」。请先在本机调整呼出绑定，再同步删除。"
            ));
        }
    }
    // 合并私有槽位后仍须能无损投影，不能把被保护的槽位静默丢弃或改为云端操作。
    if !wheels::equivalent(&wheel_projection::extract(&next)?, merged) {
        return Err("轮盘与本机专属槽位无法同时保留，请调整后重试。".into());
    }
    Ok(next)
}

// 以前参与同步的整组布局仍在本机，但已经不适合跨设备还原（如无位置布局
// 新增程序动作）。它从投影中消失不等于用户删除了它，不能传播整组删除。
fn check_hidden_layouts(before: &Wheels, base: &Data, local: &Data) -> Result<(), String> {
    for wheel in &before.wheels {
        let Some(original) = base.wheels.get(&wheel.id) else {
            continue;
        };
        let Some(public) = local.wheels.get(&wheel.id) else {
            return Err(format!(
                "轮盘「{}」已变为本机专用。请先调整布局或关闭轮盘同步，云端副本已保留。",
                wheel.name
            ));
        };
        for app in &wheel.app_overrides {
            let name = app.process.to_lowercase();
            if original.apps.keys().any(|key| key.to_lowercase() == name)
                && !public.apps.keys().any(|key| key.to_lowercase() == name)
            {
                return Err(format!(
                    "轮盘「{}」的 {} 布局已变为本机专用。请调整布局后重试，云端副本已保留。",
                    wheel.name, app.process
                ));
            }
        }
    }
    Ok(())
}

struct Input {
    exists: bool,
    before: Wheels,
    current: settings::TriggerConfiguration,
    local: Data,
}

fn load(config: &Path, last: Option<&Snapshot>, remote: &Snapshot) -> Result<Input, String> {
    if let Some(last) = last {
        last.data.validate().map_err(str::to_owned)?;
        if last.revision > remote.revision
            || (last.revision == remote.revision && last.data != remote.data)
        {
            return Err("云端轮盘版本与上次同步记录不一致，请检查服务端的数据恢复状态。".into());
        }
    }
    let (exists, before, current) = settings::read_config_pair(config, || {
        let exists = config
            .with_file_name("wheels.json")
            .try_exists()
            .map_err(|e| e.to_string())?;
        Ok((
            exists,
            Wheels::load(config)?,
            settings::load_trigger_configuration(config, true)?,
        ))
    })?;
    let empty = Data::default();
    let base = last.map_or(&empty, |last| &last.data);
    let local = if exists {
        wheel_projection::extract(&before)?
    } else if !base.wheels.is_empty() {
        // 文件缺失有可能来自外部编辑尚未落盘。仅显式保存的空轮盘表示删除。
        return Err("找不到原轮盘文件，已暂停轮盘同步。请在本机恢复或保存轮盘后重试。".into());
    } else {
        // 空白设备启动时的内置轮盘不是本机编辑。
        Data::default()
    };
    if exists {
        check_hidden_layouts(&before, base, &local)?;
    }
    Ok(Input {
        exists,
        before,
        current,
        local,
    })
}

pub(super) fn progress(config: &Path, link: &Link, remote: &Snapshot) -> Result<Progress, String> {
    let journal = history(&config.with_file_name("account-wheels.json"))?;
    let last = journal.get(&account_key(link));
    let Input {
        before,
        current,
        local,
        ..
    } = load(config, last, remote)?;
    let empty = Data::default();
    let base = last.map_or(&empty, |last| &last.data);
    let merged = wheels::reconcile(base, &local, &remote.data, None);
    if !merged.conflicts.is_empty() {
        return Ok(Progress::Conflict);
    }
    let download = !wheels::equivalent(&local, &merged.data);
    let upload = !wheels::equivalent(&remote.data, &merged.data);
    if download || upload {
        if settings::reflex::has_pending(config)? {
            return Ok(Progress::Review);
        }
        if prepare(&before, &current, &merged.data).is_err() {
            return Ok(Progress::Conflict);
        }
    }
    Ok(Progress::compare(upload, download, last == Some(remote)))
}

pub(super) fn sync(
    config: &Path,
    link: &Link,
    api: &Api,
    token: &str,
    choice: Option<(&WheelReview, ConflictChoice)>,
    changes: &mut Changes,
) -> Result<SyncResult, Error> {
    let path = config.with_file_name("account-wheels.json");
    let mut journal = history(&path)?;
    let key = account_key(link);
    let last = journal.get(&key);
    let remote = api.wheels(token)?;
    let Input {
        exists,
        before,
        current,
        local,
    } = load(config, last, &remote)?;
    let empty = Data::default();
    let base = last.map_or(&empty, |last| &last.data);
    let selected = choice.and_then(|(review, selected)| {
        (review.local == local && review.remote == remote).then_some(selected)
    });
    let merged = wheels::reconcile(base, &local, &remote.data, selected);
    if selected.is_none() && !merged.conflicts.is_empty() {
        return Ok(SyncResult::Conflict(Review::Wheels(WheelReview {
            conflicts: merged.conflicts,
            local,
            remote,
        })));
    }
    let download = !wheels::equivalent(&local, &merged.data);
    let upload = !wheels::equivalent(&remote.data, &merged.data);
    let next = if download || upload {
        if settings::reflex::has_pending(config)? {
            return Err("请先处理本机待确认的方案，再同步轮盘。".to_owned().into());
        }
        Some(prepare(&before, &current, &merged.data)?)
    } else {
        None
    };
    let saved = if upload {
        let commit = wheels::Commit {
            base_revision: remote.revision,
            data: merged.data.clone(),
        };
        match api.commit_wheels(token, commit)? {
            Save::Applied(saved)
                if saved.revision > remote.revision && saved.data == merged.data =>
            {
                saved
            }
            Save::Applied(_) => return Err(ApiError::InvalidResponse.into()),
            Save::Stale(_) => {
                return Err("轮盘在同步期间已更新，将在下次同步时重新合并。"
                    .to_owned()
                    .into())
            }
        }
    } else {
        remote
    };
    if let Some(next) = next.filter(|next| !exists || *next != before) {
        let _review = settings::reflex::wheel_routes::lock_without_proposal(config)?;
        // 复用编辑器的配对校验、旧版备份和原子写入。网络等待时不持有配置写锁。
        next.save_layout_copy_checked(
            config,
            &before,
            &current.scenes,
            &current.bindings,
            &current.excluded_applications,
        )?;
        changes.configuration = true;
    }
    if last != Some(&saved) {
        journal.insert(key, saved);
        let bytes = serde_json::to_vec(&journal).map_err(|e| e.to_string())?;
        settings::atomic_write(&path, &bytes).map_err(|e| format!("无法保存轮盘同步记录。{e}"))?;
    }
    Ok(SyncResult::Updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings::ActionSpec, wheels::WheelApplicationOverride};

    #[test]
    fn hidden_legacy_layout_is_not_an_explicit_deletion() {
        let mut old = Wheels::default();
        let slots = old.wheels[0].slots.clone();
        old.wheels[0].app_overrides.push(WheelApplicationOverride {
            process: "Chrome.exe".into(),
            slots,
        });
        let base = wheel_projection::extract(&old).unwrap();
        let private = ActionSpec::Command(crate::execution::CommandAction {
            program: "private.exe".into(),
            args: Vec::new(),
            working_directory: None,
        });
        let app = &mut old.wheels[0].app_overrides[0];
        app.process = "chrome.exe".into();
        app.slots[1].action = private.clone();
        let check = |wheels: &Wheels| {
            check_hidden_layouts(wheels, &base, &wheel_projection::extract(wheels).unwrap())
        };
        assert!(check(&old).is_err());
        old.wheels[0].app_overrides.clear();
        assert!(check(&old).is_ok());
        old.wheels[0].slots[0].action = private;
        assert!(check(&old).is_err());
        old.wheels.clear();
        assert!(check(&old).is_ok());
    }
}
