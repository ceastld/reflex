//! 桌面清单只使用本地固定模板，云端不能指定文件名、运行时或入口。
use super::{
    api::{Download, MAX_COMPILED, MAX_SOURCE},
    Plugin,
};
use crate::{action_packages, legacy_upgrade, script_runtime::check_local_path};
use omnitrigger_actions::{ActionCall, PackageCatalog};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MODIFIED: &str = "本机插件目录已有其他内容或文件已改动，请检查并备份后再安装。";
const FILES: [&str; 5] = [
    "action.json",
    "call.json",
    "main.jsx",
    "main.mjs",
    "cloud.json",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    id: Uuid,
    version: u32,
    title: String,
    source_sha256: String,
    compiled_sha256: String,
}

fn folder(root: &Path, plugin: &Plugin) -> PathBuf {
    root.join(format!("cloud-{}", plugin.id))
}

fn render(data: &impl Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(data).map_err(|e| e.to_string())
}

impl Receipt {
    fn manifest(&self, call: &ActionCall) -> Result<Vec<u8>, String> {
        render(&json!({
            "schema_version": 1, "id": call.package_id, "name": self.title,
            "version": format!("1.0.{}", self.version),
            "actions": [{
                "id": call.action_id, "title": self.title, "version": call.action_version,
                "runtime": "node", "entry": "main.mjs", "single_instance": true
            }]
        }))
    }
}

fn file(path: &Path, name: &str, limit: usize) -> Result<Vec<u8>, String> {
    let target = path.join(name);
    check_local_path(&target)?;
    let file = File::open(target).map_err(|_| MODIFIED)?;
    let meta = file.metadata().map_err(|_| MODIFIED)?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(MODIFIED.into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| MODIFIED)?;
    if bytes.len() > limit {
        return Err(MODIFIED.into());
    }
    Ok(bytes)
}

// 收据用于检测用户对本地副本的修改，不能证明代码来源。更新时只替换内容完整的目录。
fn version(path: &Path, plugin: &Plugin) -> Result<u32, String> {
    check_local_path(path)?;
    let mut count = 0;
    for entry in fs::read_dir(path).map_err(|_| MODIFIED)? {
        let name = entry.map_err(|_| MODIFIED)?.file_name();
        if !FILES.iter().any(|expected| name == *expected) {
            return Err(MODIFIED.into());
        }
        count += 1;
    }
    let bytes = file(path, "cloud.json", 4096)?;
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| MODIFIED)?;
    let call = plugin.call();
    if count != FILES.len()
        || receipt.id != plugin.id
        || receipt.version == 0
        || bytes != render(&receipt)?
        || file(path, "action.json", 4096)? != receipt.manifest(&call)?
        || file(path, "call.json", 4096)? != render(&call)?
        || format!(
            "{:x}",
            Sha256::digest(file(path, "main.jsx", MAX_SOURCE * 3)?)
        ) != receipt.source_sha256
        || format!(
            "{:x}",
            Sha256::digest(file(path, "main.mjs", MAX_COMPILED)?)
        ) != receipt.compiled_sha256
    {
        return Err(MODIFIED.into());
    }
    Ok(receipt.version)
}

fn installed_version(
    root: &Path,
    catalog: &PackageCatalog,
    plugin: &Plugin,
) -> Result<u32, String> {
    let path = folder(root, plugin);
    let version = version(&path, plugin)?;
    let entry = catalog
        .resolve(&plugin.call())
        .map_err(|error| format!("动作库未能加载插件。{error}"))?;
    let expected = path.canonicalize().map_err(|e| e.to_string())?;
    if entry.package_root != expected
        || entry.entry_path != expected.join("main.mjs")
        || entry.definition.runtime != "node"
        || !entry.definition.single_instance
    {
        return Err("动作包标识已被其他目录使用。".into());
    }
    Ok(version)
}

pub(super) fn with_status(config: &Path, mut plugins: Vec<Plugin>) -> Vec<Plugin> {
    let root = action_packages::root(config);
    if plugins.is_empty() {
        return plugins;
    }
    let catalog = check_local_path(&root).map(|_| PackageCatalog::load(&root));
    for plugin in &mut plugins {
        let status = catalog.as_ref().map_err(Clone::clone).and_then(|catalog| {
            let path = folder(&root, plugin);
            check_local_path(&path)?;
            if path.try_exists().map_err(|e| e.to_string())? {
                installed_version(&root, catalog, plugin).map(Some)
            } else if catalog.package_ids().contains(&plugin.call().package_id) {
                Err("动作包标识已被其他目录使用。".into())
            } else {
                Ok(None)
            }
        });
        (plugin.installed, plugin.local_issue) = match status {
            Ok(version) => (version, None),
            Err(issue) => (None, Some(issue)),
        };
    }
    plugins
}

pub(crate) fn verify(
    config: &Path,
    plugin: &Plugin,
    catalog: &PackageCatalog,
) -> Result<(), String> {
    let root = action_packages::root(config);
    check_local_path(&root)?;
    let actual = installed_version(&root, catalog, plugin)?;
    if Some(actual) != plugin.installed {
        return Err("本机版本已更改，请刷新插件库。".into());
    }
    Ok(())
}

fn write_package(path: &Path, plugin: &Plugin, download: &Download) -> Result<(), String> {
    let receipt = Receipt {
        id: plugin.id,
        version: plugin.version,
        title: plugin.title.clone(),
        source_sha256: format!("{:x}", Sha256::digest(&download.source)),
        compiled_sha256: download.sha256.clone(),
    };
    let call = plugin.call();
    let write = |name: &str, bytes: &[u8]| {
        let target = path.join(name);
        check_local_path(&target)?;
        File::create_new(target)
            .and_then(|mut f| {
                f.write_all(bytes)?;
                f.sync_all()
            })
            .map_err(|e| format!("写入插件文件失败。{e}"))
    };
    write("main.jsx", download.source.as_bytes())?;
    write("main.mjs", download.compiled.as_bytes())?;
    write("call.json", &render(&call)?)?;
    write("action.json", &receipt.manifest(&call)?)?;
    write("cloud.json", &render(&receipt)?)
}

pub(super) fn install(config: &Path, plugin: &Plugin, download: &Download) -> Result<(), String> {
    if let Some(issue) = &plugin.local_issue {
        return Err(issue.clone());
    }
    let config = std::path::absolute(config).map_err(|e| e.to_string())?;
    let _lock = legacy_upgrade::IndexGuard::acquire(&config).map_err(|e| e.to_string())?;
    legacy_upgrade::block_config(&config).map_err(|e| e.to_string())?;
    let root = action_packages::root(&config);
    let dest = folder(&root, plugin);
    check_local_path(&dest)?;
    let present = dest.try_exists().map_err(|e| e.to_string())?;
    if present {
        let old = version(&dest, plugin)?;
        if old >= plugin.version {
            return Err("本机已有相同或更高版本，请刷新插件库。".into());
        }
        if Some(old) != plugin.installed {
            return Err("本机插件已更改，请刷新后再更新。".into());
        }
    } else if plugin.installed.is_some() {
        return Err("本机插件已移除，请刷新后再安装。".into());
    }

    // 在同一磁盘、动作目录之外准备，避免扫描动作时把暂存和备份识别为重复包。
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let work = tempfile::Builder::new()
        .prefix(".cloud-plugin-")
        .tempdir_in(config.parent().ok_or("无效的配置路径。")?)
        .map_err(|e| e.to_string())?;
    let new = work.path().join("new");
    let old = work.path().join("old");
    fs::create_dir(&new).map_err(|e| e.to_string())?;
    write_package(&new, plugin, download)?;
    version(&new, plugin)?;
    check_local_path(&dest)?;
    if present {
        fs::rename(&dest, &old).map_err(|e| format!("无法备份当前版本。{e}"))?;
    }
    let mut published = false;
    let result = (|| {
        if present && Some(version(&old, plugin)?) != plugin.installed {
            return Err(MODIFIED.into());
        }
        fs::rename(&new, &dest).map_err(|e| format!("安装插件失败。{e}"))?;
        published = true;
        let actual = installed_version(&root, &PackageCatalog::load(&root), plugin)?;
        if actual != plugin.version {
            return Err(MODIFIED.into());
        }
        Ok(())
    })();
    if let Err(reason) = result {
        if (published && fs::rename(&dest, &new).is_err())
            || (present && fs::rename(&old, &dest).is_err())
        {
            let saved = work.keep();
            return Err(format!(
                "{reason} 自动恢复失败，已保留工作目录 {}",
                saved.display()
            ));
        }
        return Err(reason);
    }
    Ok(())
}
