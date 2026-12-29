//! 经核对后才能提交链接或文件。只允许固定的收藏接口，不接受外部方法名或管理命令。
use super::{files, folders, valid_title, valid_url, Folder, Host, Link, Store};
use crate::eaclip::{local_url, ACCESS_DENIED};
use serde_json::{json, Value};

#[cfg(test)]
mod file_tests;
mod paths;
#[cfg(test)]
mod tests;

const UNKNOWN: &str = "EaClip 未确认链接是否保存，请先检查收藏。未重复提交。";
const READ_FAILED: &str = "无法读取 EaClip 收藏目录，请检查宿主或改选根目录。";
const NOT_READY: &str = "EaClip 实例已变化或不可用，本次请求未提交。";

enum Request<'a> {
    Folders,
    Save(Link<'a>),
    SaveFiles(paths::Batch<'a>),
    VerifyFiles(&'a paths::CreatedIds<'a>),
}

fn with_parent(mut params: Value, folder: Option<&Folder>) -> Result<Value, String> {
    if let Some(folder) = folder {
        if folder.id.trim().is_empty()
            || folder.id != folder.id.trim()
            || folder.id.eq_ignore_ascii_case("root")
            || folder.id.eq_ignore_ascii_case("__cea:detached-orphans")
        {
            return Err(super::CHANGED.into());
        }
        params["parentId"] = json!(folder.id);
    }
    Ok(params)
}

impl Request<'_> {
    fn envelope(&self, id: &str) -> Result<Value, String> {
        match self {
            Self::Folders => Ok(json!({"id":id, "method":"favor.tree.get", "params":{}})),
            Self::Save(link) => {
                // 旧宿主在 URL 省略或为空时会尝试询问其他程序。这里始终传入原网址。
                if !valid_url(link.url)
                    || !valid_title(link.title)
                    || link.title != link.title.trim()
                {
                    return Err(super::BAD_PAGE.into());
                }
                let params = with_parent(json!({"url":link.url, "title":link.title}), link.folder)?;
                Ok(json!({"id":id, "method":"favor.link.add", "params":params}))
            }
            Self::SaveFiles(batch) => {
                let params = batch.params()?;
                Ok(json!({"id":id, "method":"favor.paths.add", "params":params}))
            }
            Self::VerifyFiles(ids) => {
                Ok(json!({"id":id, "method":"favor.item.getByIds", "params":{"ids":ids}}))
            }
        }
    }

    fn failure(&self) -> &'static str {
        match self {
            Self::Folders => READ_FAILED,
            Self::Save(_) => UNKNOWN,
            Self::SaveFiles(_) | Self::VerifyFiles(_) => paths::UNCERTAIN,
        }
    }

    fn decode(&self, id: &str, mut data: Value) -> Result<Value, String> {
        let valid_result = match self {
            Self::VerifyFiles(_) => data["result"].is_array(),
            _ => data["result"].is_object(),
        };
        if data["id"] != id || data["ok"] != true || !data["error"].is_null() || !valid_result {
            return Err(self.failure().into());
        }
        let result = data["result"].take();
        if let Self::Save(link) = self {
            let parent = link.folder.map_or("", |folder| folder.id.as_str());
            if result["id"].as_str().is_none_or(|s| s.trim().is_empty())
                || result["kind"] != "LinkClipItem"
                || result["isFolder"] != false
                || result["parentId"] != parent
                || result["linkUrl"] != link.url
                || result["linkTitle"] != link.title
            {
                return Err(UNKNOWN.into());
            }
        }
        Ok(result)
    }

    fn post(&self, client: &ureq::Agent, endpoint: &str) -> Result<Value, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let body = self.envelope(&id)?;
        let mut response = client
            .post(endpoint)
            .send_json(body)
            .map_err(|_| self.failure())?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 if matches!(self, Self::Folders | Self::Save(_)) => {
                return Err(ACCESS_DENIED.into())
            }
            _ => return Err(self.failure().into()),
        }
        let limit = match self {
            Self::Folders => 8 * 1024 * 1024,
            Self::Save(_) | Self::SaveFiles(_) | Self::VerifyFiles(_) => 256 * 1024,
        };
        let data = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_json()
            .map_err(|_| self.failure())?;
        self.decode(&id, data)
    }
}

impl Host {
    fn page_link_rpc(&self, request: Request<'_>) -> Result<Value, String> {
        // 等待用户期间宿主可能切换，每次都重验监听者、窗口和开发宿主的日常数据目录。
        self.check_owner().map_err(|_| NOT_READY)?;
        if !self.ready().map_err(|_| NOT_READY)? {
            return Err(NOT_READY.into());
        }
        if let Request::SaveFiles(batch) = &request {
            batch.recheck(files::inspect)?;
            self.check_owner().map_err(|_| NOT_READY)?;
        }
        let result = request.post(&self.client, &local_url("rpc"))?;
        self.check_owner().map_err(|_| request.failure())?;
        Ok(result)
    }
}

impl Store for Host {
    fn folders(&self) -> Result<Vec<Folder>, String> {
        let tree = self.page_link_rpc(Request::Folders)?;
        folders::parse(&tree)
    }

    fn add(&self, link: Link<'_>) -> Result<(), String> {
        self.page_link_rpc(Request::Save(link)).map(drop)
    }

    fn add_files(
        &self,
        paths: &[String],
        directories: &[bool],
        folder: Option<&Folder>,
    ) -> Result<(), String> {
        paths::save(paths, directories, folder, |request| {
            self.page_link_rpc(request)
        })
    }
}
