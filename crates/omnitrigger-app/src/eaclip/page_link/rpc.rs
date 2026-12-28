//! 只有这里可提交经核对的链接。固定两个 Bridge 方法，禁止传入方法名、任意参数或管理命令。
use super::{folders, valid_title, valid_url, Folder, Host, Link, Store};
use crate::eaclip::{local_url, ACCESS_DENIED};
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

const UNKNOWN: &str = "EaClip 未确认链接是否保存，请先检查收藏。未重复提交。";
const READ_FAILED: &str = "无法读取 EaClip 收藏目录，请检查宿主或改选根目录。";
const NOT_READY: &str = "EaClip 实例已变化或不可用，本次请求未提交。";

enum Request<'a> {
    Folders,
    Save(Link<'a>),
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
                let mut params = json!({"url":link.url, "title":link.title});
                if let Some(folder) = link.folder {
                    if folder.id.trim().is_empty()
                        || folder.id != folder.id.trim()
                        || folder.id.eq_ignore_ascii_case("root")
                        || folder.id.eq_ignore_ascii_case("__cea:detached-orphans")
                    {
                        return Err(super::CHANGED.into());
                    }
                    params["parentId"] = json!(folder.id);
                }
                Ok(json!({"id":id, "method":"favor.link.add", "params":params}))
            }
        }
    }

    fn failure(&self) -> &'static str {
        match self {
            Self::Folders => READ_FAILED,
            Self::Save(_) => UNKNOWN,
        }
    }

    fn decode(&self, id: &str, mut data: Value) -> Result<Value, String> {
        if data["id"] != id
            || data["ok"] != true
            || !data["error"].is_null()
            || !data["result"].is_object()
        {
            return Err(self.failure().into());
        }
        let result = data["result"].take();
        if let Self::Save(link) = self {
            let parent = link.folder.map_or("", |folder| folder.id.as_str());
            if !result["id"].as_str().is_some_and(|s| !s.trim().is_empty())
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
            401 | 403 => return Err(ACCESS_DENIED.into()),
            _ => return Err(self.failure().into()),
        }
        let limit = match self {
            Self::Folders => 8 * 1024 * 1024,
            Self::Save(_) => 256 * 1024,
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
}
