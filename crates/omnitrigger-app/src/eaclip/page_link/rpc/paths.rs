use super::{files, with_parent, Folder, Request};
use serde_json::{json, Value};
use std::collections::HashSet;
use uuid::{Uuid, Variant, Version};

pub(super) const UNCERTAIN: &str = "文件收藏可能已写入，请先在 EaClip 检查条目和类型。未重复提交。";
const CHANGED: &str = "文件路径或类型已变化，未提交。请重新选择。";

#[derive(Clone, Copy)]
pub(super) struct Batch<'a> {
    paths: &'a [String],
    directories: &'a [bool],
    folder: Option<&'a Folder>,
}

// 仅完整通过写入回执核对的新 ID 可以用于批量回读。
#[derive(serde::Serialize)]
pub(super) struct CreatedIds<'a>(Vec<&'a str>);

impl Batch<'_> {
    pub(super) fn params(&self) -> Result<Value, String> {
        with_parent(json!({"paths":self.paths}), self.folder)
    }

    pub(super) fn recheck(
        &self,
        inspect: impl FnOnce(&[String]) -> Result<Vec<bool>, String>,
    ) -> Result<(), String> {
        if inspect(self.paths)? != self.directories {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    fn created<'a>(&self, result: &'a Value) -> Result<CreatedIds<'a>, String> {
        let ids = result["createdIds"].as_array().ok_or(UNCERTAIN)?;
        if result["ok"] != true
            || result["count"].as_u64() != Some(self.paths.len() as u64)
            || ids.len() != self.paths.len()
        {
            return Err(UNCERTAIN.into());
        }
        let mut seen = HashSet::new();
        let mut ordered = Vec::with_capacity(ids.len());
        for value in ids {
            let id = value.as_str().ok_or(UNCERTAIN)?;
            // EaClip 为每条路径分配小写、无分隔符的 UUID v4。
            let parsed = Uuid::try_parse(id).map_err(|_| UNCERTAIN)?;
            if parsed.get_variant() != Variant::RFC4122
                || parsed.get_version() != Some(Version::Random)
                || parsed.simple().to_string() != id
                || self.folder.is_some_and(|f| f.id.eq_ignore_ascii_case(id))
                || !seen.insert(id)
            {
                return Err(UNCERTAIN.into());
            }
            ordered.push(id);
        }
        Ok(CreatedIds(ordered))
    }

    fn verify(&self, ids: &CreatedIds<'_>, result: &Value) -> Result<(), String> {
        let items = result.as_array().ok_or(UNCERTAIN)?;
        if items.len() != self.paths.len() {
            return Err(UNCERTAIN.into());
        }
        let parent = self.folder.map_or("", |folder| folder.id.as_str());
        // getByIds 按请求顺序返回，缺失项会跳过。失效路径可能被宿主收藏成文字。
        for (i, item) in items.iter().enumerate() {
            let kind = if self.directories[i] {
                "Directory"
            } else {
                "File"
            };
            if item["id"] != ids.0[i]
                || item["parentId"] != parent
                || item["kind"] != kind
                || item["isFolder"] != false
                || item["fileCount"].as_u64() != Some(1)
                || item["filePaths"] != json!([self.paths[i]])
            {
                return Err(UNCERTAIN.into());
            }
        }
        Ok(())
    }
}

pub(super) fn save(
    paths: &[String],
    directories: &[bool],
    folder: Option<&Folder>,
    mut rpc: impl FnMut(Request<'_>) -> Result<Value, String>,
) -> Result<(), String> {
    files::validate_paths(paths)?;
    if paths.is_empty() || paths.len() != directories.len() {
        return Err(CHANGED.into());
    }
    let batch = Batch {
        paths,
        directories,
        folder,
    };
    let receipt = rpc(Request::SaveFiles(batch))?;
    let ids = batch.created(&receipt)?;
    // 此时写入已经发生。即使回读前实例失效，也不能再提示“未提交”。
    let items = rpc(Request::VerifyFiles(&ids)).map_err(|_| UNCERTAIN)?;
    batch.verify(&ids, &items)
}
