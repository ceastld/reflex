//! 只认 EaClip 在标准安装目录发布的开发宿主登记。这里的路径绝不用于启动进程。
use super::PORT;
use omnitrigger_windows::{stat_local_path, LocalPathKind};
use serde::Deserialize;
use std::{fs::File, io::Read, os::windows::fs::OpenOptionsExt, path::Path};
use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

const INVALID: &str = "无法核实正在运行的 EaClip 开发宿主登记，未连接。";
const WRONG_ROOT: &str = "EaClip 开发宿主的数据目录与登记不符或处于隔离模式，未发送命令。";
const MAX_BYTES: u64 = 16 * 1024;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Registration {
    schema_version: u32,
    profile: String,
    api_port: u16,
    executable: String,
    data_root: String,
}

// 只反序列化用于核实宿主身份的字段，不保存或显示其余诊断信息。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DataPaths {
    data_root: String,
    isolated_from_csharp: bool,
    product_folder: String,
    storage_format: String,
    fallback_from: Option<String>,
}

// 仅移除 Win32 长路径前缀。UNC、设备路径、相对路径等仍由 stat_local_path 拒绝。
fn path_text(path: &str) -> &str {
    path.strip_prefix(r"\\?\").unwrap_or(path)
}

fn same_path(left: &str, right: &str) -> bool {
    let normalize = |s: &str| path_text(s).replace('/', "\\");
    let left = normalize(left);
    let right = normalize(right);
    Path::new(&left).is_absolute()
        && Path::new(&right).is_absolute()
        && left
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(right.trim_end_matches('\\'))
}

fn local(path: &str, kind: LocalPathKind) -> bool {
    stat_local_path(path_text(path), || Ok(())) == Ok(kind)
}

impl Registration {
    pub(super) fn load(dir: &Path, image: &Path) -> Result<Self, String> {
        let image = image.to_str().ok_or(INVALID)?;
        if !path_text(image)
            .to_ascii_lowercase()
            .ends_with(r"\.dev\cliphost-gpui\cliphost-gpui.exe")
        {
            return Err(INVALID.into());
        }
        let path = dir.join("dev-host.json");
        if !local(path.to_str().ok_or(INVALID)?, LocalPathKind::File) {
            return Err(INVALID.into());
        }
        let file = File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)
            .map_err(|_| INVALID)?;
        let meta = file.metadata().map_err(|_| INVALID)?;
        if !meta.is_file() || !crate::local_files::is_plain(&meta) || meta.len() > MAX_BYTES {
            return Err(INVALID.into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| INVALID)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(INVALID.into());
        }
        let entry: Self =
            crate::local_files::parse_config_json_bytes(&bytes).map_err(|_| INVALID)?;
        if entry.schema_version != 1
            || entry.profile != "debug"
            || entry.api_port != PORT
            || !same_path(image, &entry.executable)
            || !local(&entry.executable, LocalPathKind::File)
            || !local(&entry.data_root, LocalPathKind::Directory)
        {
            return Err(INVALID.into());
        }
        Ok(entry)
    }

    pub(super) fn check_paths(&self, paths: DataPaths) -> Result<(), String> {
        if paths.isolated_from_csharp
            || paths.storage_format != "csharp-documents"
            || paths.product_folder != "BetterClipTauri"
            || paths.fallback_from.is_some()
            || !same_path(&paths.data_root, &self.data_root)
        {
            return Err(WRONG_ROOT.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::fs;

    #[test]
    fn only_a_complete_registration_for_the_listening_dev_image_is_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let record = dir.join("dev-host.json");
        let image = dir.join(r".dev\cliphost-gpui\cliphost-gpui.exe");
        fs::create_dir_all(image.parent().unwrap()).unwrap();
        fs::write(&image, b"fixture").unwrap();
        let valid = json!({
            "schemaVersion":1, "profile":"debug", "apiPort":PORT,
            "executable":image, "dataRoot":dir
        });
        let publish = |value: &Value| fs::write(&record, value.to_string()).unwrap();
        assert!(Registration::load(dir, &image).is_err());
        publish(&valid);
        let first = Registration::load(dir, &image).unwrap();
        assert!(Registration::load(
            dir,
            &dir.join(r"other\.dev\cliphost-gpui\cliphost-gpui.exe")
        )
        .is_err());
        for (key, value) in [
            ("schemaVersion", json!(2)),
            ("profile", json!("release")),
            ("apiPort", json!(PORT + 1)),
            ("executable", json!(dir.join("cliphost-gpui.exe"))),
            ("extra", json!(1)),
            ("dataRoot", Value::Null),
            ("dataRoot", json!(image)),
            ("dataRoot", json!("relative")),
            ("dataRoot", json!(r"\\server\share")),
            ("dataRoot", json!(r"\\?\UNC\server\share")),
            ("dataRoot", json!(dir.join("absent"))),
        ] {
            let mut invalid = valid.clone();
            invalid[key] = value;
            publish(&invalid);
            assert!(Registration::load(dir, &image).is_err(), "{key}");
        }
        let wrong = dir.join("cliphost-gpui.exe");
        fs::write(&wrong, b"fixture").unwrap();
        let mut changed = valid.clone();
        changed["executable"] = json!(wrong);
        publish(&changed);
        assert!(Registration::load(dir, &wrong).is_err());
        let mut changed = valid;
        changed["dataRoot"] = json!(image.parent().unwrap());
        publish(&changed);
        assert!(first != Registration::load(dir, &image).unwrap());
        fs::write(&record, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(Registration::load(dir, &image).is_err());
    }

    #[test]
    fn data_paths_require_the_registered_root_and_nonisolated_product_storage() {
        let entry: Registration = serde_json::from_value(json!({
            "schemaVersion":1, "profile":"debug", "apiPort":PORT,
            "executable":r"D:\repo\.dev\cliphost-gpui\cliphost-gpui.exe",
            "dataRoot":r"D:\Product\Documents"
        }))
        .unwrap();
        let valid = json!({
            "dataRoot":r"\\?\d:\Product\Documents", "isolatedFromCsharp":false,
            "storageFormat":"csharp-documents", "productFolder":"BetterClipTauri",
            "fallbackFrom":null, "databaseRecovery":{}
        });
        let accepts = |value| {
            serde_json::from_value(value).is_ok_and(|paths| entry.check_paths(paths).is_ok())
        };
        assert!(accepts(valid.clone()));
        for (key, value) in [
            ("dataRoot", json!(r"D:\Other\Documents")),
            ("dataRoot", json!(r"D:\Product\Documents2")),
            ("dataRoot", json!(r"\\?\UNC\server\Product\Documents")),
            ("isolatedFromCsharp", json!(true)),
            ("isolatedFromCsharp", Value::Null),
            ("storageFormat", json!("rust-relational")),
            ("productFolder", json!("other")),
            ("fallbackFrom", json!(r"D:\Other")),
        ] {
            let mut data = valid.clone();
            data[key] = value;
            assert!(!accepts(data), "{key}");
        }
    }
}
