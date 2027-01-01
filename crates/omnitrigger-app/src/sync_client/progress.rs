//! 账号锁内只读核对。仅返回方向，不把配置、历史编号或本机错误带给网页。
use super::{account_key, projection, wheel_sync, Api, ApiError, Device, Journal, Link};
use crate::{appearance, settings};
use omnitrigger_sync::{reconcile, Collection, Snapshot, WorkspaceData};
use serde::Serialize;
use std::{path::Path, thread};

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Progress {
    Synced,
    Upload,
    Download,
    Merge,
    Conflict,
    Pending,
    Review,
    Unsupported,
    Error,
    Off,
}

impl Progress {
    pub(super) fn compare(upload: bool, download: bool, recorded: bool) -> Self {
        match (upload, download, recorded) {
            (true, true, _) => Self::Merge,
            (true, false, _) => Self::Upload,
            (false, true, _) => Self::Download,
            (false, false, false) => Self::Pending,
            (false, false, true) => Self::Synced,
        }
    }
}

fn triggers(
    config: &Path,
    device: &Device,
    remote: &Snapshot,
    collection: Collection,
) -> Result<Progress, String> {
    let theme = appearance::load(config)?;
    let current = settings::load_trigger_configuration(config, true)?;
    let (local, ids) = device.project(config, theme, &current, remote, collection)?;
    let empty = WorkspaceData::default();
    let base = device.baseline.as_ref().map_or(&empty, |last| &last.data);
    let merged = reconcile(base, &local, &remote.data, None);
    if !merged.conflicts.is_empty() {
        return Ok(Progress::Conflict);
    }
    // 合并后还要验证未参与同步的本机组合能否与新配置共存。
    let Ok(plan) = projection::plan(&current, theme, &ids, &merged.data, collection) else {
        return Ok(Progress::Conflict);
    };
    Ok(Progress::compare(
        merged.data != remote.data,
        merged.data != local || plan.changes(&current, theme),
        device.baseline.as_ref() == Some(remote) && device.ids == plan.ids,
    ))
}

fn inspect<T>(
    result: Result<T, ApiError>,
    check: impl FnOnce(&T) -> Result<Progress, String>,
) -> Result<Progress, String> {
    match result {
        Ok(snapshot) => Ok(check(&snapshot).unwrap_or(Progress::Error)),
        Err(ApiError::Unauthorized) => Err(ApiError::Unauthorized.message()),
        Err(ApiError::GesturesUnsupported | ApiError::WheelsUnsupported) => {
            Ok(Progress::Unsupported)
        }
        Err(_) => Ok(Progress::Error),
    }
}

pub(super) fn read(
    config: &Path,
    link: &Link,
    api: &Api,
    token: &str,
    device: &Device,
) -> Result<(Progress, Progress, Progress), String> {
    // 身份已核实。各项并行读取，避免慢连接的三次超时累加占用账号锁。
    // 未开启的集合不发请求，也不读本机记录。
    thread::scope(|scope| {
        let gestures = link
            .gestures
            .then(|| scope.spawn(|| api.workspace(token, Collection::Gestures)));
        let wheels = link.wheels.then(|| scope.spawn(|| api.wheels(token)));
        let basic = inspect(api.workspace(token, Collection::Basic), |remote| {
            triggers(config, device, remote, Collection::Basic)
        })?;
        let gestures = match gestures {
            None => Progress::Off,
            Some(task) => inspect(
                task.join().unwrap_or(Err(ApiError::Unavailable)),
                |remote| {
                    let journal = Journal::read(&config.with_file_name("account-gestures.json"))?;
                    let device = journal.devices.get(&account_key(link));
                    triggers(
                        config,
                        device.unwrap_or(&Device::default()),
                        remote,
                        Collection::Gestures,
                    )
                },
            )?,
        };
        let wheels = match wheels {
            None => Progress::Off,
            Some(task) => inspect(
                task.join().unwrap_or(Err(ApiError::Unavailable)),
                |remote| wheel_sync::progress(config, link, remote),
            )?,
        };
        Ok((basic, gestures, wheels))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_or_rolled_back_snapshot_cannot_confirm_a_previous_sync() {
        let mut snapshot = Snapshot {
            revision: 3,
            data: WorkspaceData::default(),
        };
        let device = Device {
            baseline: Some(snapshot.clone()),
            ..Default::default()
        };
        assert!(device.check_version(&snapshot).is_ok());
        snapshot.revision = 2;
        assert!(device.check_version(&snapshot).is_err());
        snapshot.revision = 3;
        snapshot.data.theme = Some(omnitrigger_sync::Theme::Light);
        assert!(device.check_version(&snapshot).is_err());
        snapshot.revision = 4;
        assert!(device.check_version(&snapshot).is_ok());
    }

    #[test]
    fn status_requires_a_matching_record_even_if_the_content_already_matches() {
        assert_eq!(Progress::compare(false, false, true), Progress::Synced);
        assert_eq!(Progress::compare(false, false, false), Progress::Pending);
        for recorded in [true, false] {
            assert_eq!(Progress::compare(true, true, recorded), Progress::Merge);
            assert_eq!(Progress::compare(true, false, recorded), Progress::Upload);
            assert_eq!(Progress::compare(false, true, recorded), Progress::Download);
        }
    }

    #[test]
    fn expired_sessions_fail_the_whole_check_and_other_errors_are_isolated() {
        let fail = |error| inspect::<()>(Err(error), |_| unreachable!());
        assert!(fail(ApiError::Unauthorized).is_err());
        assert_eq!(fail(ApiError::Unavailable).unwrap(), Progress::Error);
        assert_eq!(fail(ApiError::InvalidResponse).unwrap(), Progress::Error);
        assert_eq!(
            fail(ApiError::WheelsUnsupported).unwrap(),
            Progress::Unsupported
        );
        assert_eq!(
            fail(ApiError::GesturesUnsupported).unwrap(),
            Progress::Unsupported
        );
        assert_eq!(
            inspect(Ok(()), |_| Err("私有路径".into())).unwrap(),
            Progress::Error
        );
    }
}
