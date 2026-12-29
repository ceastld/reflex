//! 轮盘直连与触发器方案共用一个待确认文件。命令行只能选已有的候选，不接收动作正文。
use super::*;
#[cfg(test)]
mod tests;
use crate::{
    plugins::{PluginActionRef, Plugins},
    reflex_home::routes,
    wheels::{WheelDefinition, Wheels},
};

impl Request {
    pub(crate) fn has_routes(&self) -> bool {
        self.changes
            .iter()
            .any(|change| change.get("wheel_route").is_some())
    }
}

fn source(
    config: &Path,
    id: &str,
) -> Result<(WheelDefinition, TriggerConfiguration, String), String> {
    let path = config.with_file_name("wheels.json");
    crate::script_runtime::check_local_path(config)?;
    crate::script_runtime::check_local_path(&path)?;
    read_config_pair(config, || {
        let (data, bindings_hash) = snapshot(config)?;
        let text = fs::read_to_string(&path).map_err(|e| format!("读取轮盘失败：{e}"))?;
        let wheel = Wheels::decode(&text)?
            .wheels
            .into_iter()
            .find(|wheel| wheel.id == id)
            .ok_or("未找到指定轮盘。")?;
        let base =
            hash(format!("wheel-routes:{bindings_hash}:{}", hash(text.as_bytes())).as_bytes());
        Ok((wheel, data.configuration, base))
    })
}

pub(crate) fn list(config: &Path, id: &str) -> Result<Value, String> {
    catalog(config, id, false)
}

pub(crate) fn cleanup(config: &Path, id: &str) -> Result<Value, String> {
    catalog(config, id, true)
}

fn catalog(config: &Path, id: &str, cleanup: bool) -> Result<Value, String> {
    let (wheel, data, base) = source(config, id)?;
    let query = if cleanup {
        routes::cleanup
    } else {
        routes::list
    };
    let items = query(&wheel, &data.bindings, &data.excluded_applications);
    Ok(json!({"wheel":wheel.id, "name":wheel.name, "base":base, "items":items}))
}

pub(super) fn check_dependencies(
    config: &Path,
    test_data: bool,
    change: &routes::Change,
) -> Result<(), String> {
    if test_data {
        return Err("轮盘直连仅可在日常档提交。".into());
    }
    // 只按已验证的候选检查安装状态，不读取网页、剪贴板或浏览器配置内容。
    if change.rows.iter().any(|row| match row.route {
        routes::Route::Chrome(_) => true,
        routes::Route::EaClip(verb) => verb.needs_page_connector(),
        routes::Route::SearchPrefix
        | routes::Route::OpenLinks
        | routes::Route::EditWheel
        | routes::Route::ClearDesktopPage
        | routes::Route::ClearDisabledHide => false,
    }) {
        check_browser_connector(config)?;
    }
    let mut verbs = change
        .rows
        .iter()
        .filter_map(|row| match row.route {
            routes::Route::EaClip(verb) => Some(verb),
            _ => None,
        })
        .peekable();
    if verbs.peek().is_some() {
        let plugins = Plugins::for_eaclip_check(config, test_data).map_err(|e| e.to_string())?;
        for verb in verbs {
            plugins
                .eaclip_verb(&PluginActionRef::eaclip(verb), false)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub(super) fn prepare_routes(config: &Path, record: Record) -> Result<Preview, String> {
    let request = &record.request;
    let id = request
        .changes
        .first()
        .and_then(|item| item["wheel_route"]["wheel"].as_str())
        .ok_or("不能混合提交轮盘直连和快捷键。")?;
    let (wheel, data, base) = source(config, id)?;
    if request.base.as_ref() != Some(&base) {
        return Err("轮盘或触发器已变化，请用 wheel-routes 重新获取候选和 base。".into());
    }
    let change = routes::plan(
        &wheel,
        &data.bindings,
        &data.excluded_applications,
        &request.changes,
    )?;
    crate::wheel_scenes::check_wheel(&change.after, &data.scenes)?;
    Ok(Preview {
        title: request.title.clone(),
        ids: vec![],
        next: data.bindings.clone(),
        before: data.bindings,
        undo: false,
        routes: Some(std::rc::Rc::new(change)),
        record,
    })
}

/// 本机直接保存时持有到轮盘写完。只在方案锁内检查文件是否缺失，不解析或清理草稿。
pub(crate) fn lock_without_proposal(config: &Path) -> Result<fs::File, String> {
    const UNAVAILABLE: &str = "无法安全检查待确认方案，请检查本地文件和访问权限后重试。";
    let path = path_for(config, false).map_err(|_| UNAVAILABLE)?;
    let lock_path = config_lock_path(&path)?;
    crate::script_runtime::check_local_path(&lock_path).map_err(|_| UNAVAILABLE)?;
    match lock_path.symlink_metadata() {
        Ok(meta) if meta.is_file() && crate::local_files::is_plain(&meta) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(UNAVAILABLE.into()),
    }
    let lock = lock_config(&path, "定制方案")?;
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(lock),
        Ok(meta) if meta.is_file() && crate::local_files::is_plain(&meta) => {
            Err("已有待确认方案，请先回到首页处理。".into())
        }
        _ => Err(UNAVAILABLE.into()),
    }
}

/// 从核对当前草稿到写完轮盘一直持有方案锁。轮盘自身仍执行保存时的并发检查。
pub(crate) struct ReviewGuard {
    _lock: fs::File,
    path: PathBuf,
}

impl Preview {
    pub(crate) fn same_route_proposal(&self, other: &Self) -> bool {
        self.routes.is_some() && self.record == other.record && self.routes == other.routes
    }

    pub(crate) fn lock_routes(
        &self,
        config: &Path,
        live: &[Binding],
    ) -> Result<ReviewGuard, String> {
        self.verify(live)?;
        let path = path_for(config, false)?;
        let lock = lock_config(&path, "定制方案")?;
        let current = pending(config, false)?.ok_or(STALE)?;
        if !self.same_route_proposal(&current) {
            return Err(STALE.into());
        }
        Ok(ReviewGuard { _lock: lock, path })
    }
}

impl ReviewGuard {
    pub(crate) fn finish(self) -> Option<String> {
        fs::remove_file(&self.path)
            .err()
            .map(|e| format!("轮盘已保存，清理待确认方案失败：{e}"))
    }
}
