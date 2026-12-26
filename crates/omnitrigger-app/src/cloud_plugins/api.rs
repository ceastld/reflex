use super::Plugin;
use serde::{
    de::{DeserializeOwned, Error as _},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fmt::Write, time::Duration};
use ureq::{http::Response, Body};
use uuid::Uuid;

const ENDPOINT: &str = "https://alinko.cc/_alinko_chat/actions/reflex-device";
const SMALL: u64 = 4096;
const LIST: u64 = 128 * 1024;
const DOWNLOAD: u64 = 2 * 1024 * 1024;

pub(super) const MAX_COMPILED: usize = 512 * 1024;
pub(super) const MAX_SOURCE: usize = 50_000;

#[derive(Debug)]
pub(super) enum Error {
    Invalid,
    Unauthorized,
    Changed,
    Unavailable,
    Busy,
}

impl Error {
    pub(super) fn message(&self) -> String {
        match self {
            Self::Invalid => "插件库响应校验失败，请刷新后重试。",
            Self::Unauthorized => "连接已失效，请重新连接插件库。",
            Self::Changed => "云端插件已更新或删除，请刷新后重试。",
            Self::Unavailable => "暂时无法连接 Alinko 插件库，请稍后重试。",
            Self::Busy => "请求过于频繁，请稍后重试。",
        }
        .into()
    }
}

pub(super) fn canonical_id<'de, D: Deserializer<'de>>(input: D) -> Result<Uuid, D::Error> {
    let text = String::deserialize(input)?;
    Uuid::parse_str(&text)
        .ok()
        .filter(|id| {
            id.get_version_num() == 4
                && id.get_variant() == uuid::Variant::RFC4122
                && id.to_string() == text
        })
        .ok_or_else(|| D::Error::custom("插件标识无效"))
}

fn bearer(token: &[u8; 32]) -> String {
    let mut text = String::from("Bearer ");
    for byte in token {
        write!(text, "{byte:02x}").expect("写入字符串");
    }
    text
}

fn send(token: Option<&[u8; 32]>, body: Value) -> Result<Response<Body>, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.post(ENDPOINT);
    if let Some(token) = token {
        request = request.header("Authorization", bearer(token));
    }
    let response = request.send_json(body).map_err(|_| Error::Unavailable)?;
    match response.status().as_u16() {
        200 | 202 => Ok(response),
        401 => Err(Error::Unauthorized),
        404 | 409 => Err(Error::Changed),
        429 => Err(Error::Busy),
        500..=599 => Err(Error::Unavailable),
        _ => Err(Error::Invalid),
    }
}

fn decode<T: DeserializeOwned>(mut response: Response<Body>, limit: u64) -> Result<T, Error> {
    if response.status().as_u16() != 200 {
        return Err(Error::Invalid);
    }
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_json()
        .map_err(|_| Error::Invalid)
}

pub(super) fn init(token: &[u8; 32]) -> Result<Uuid, String> {
    #[derive(Deserialize)]
    struct Ticket {
        #[serde(deserialize_with = "canonical_id")]
        id: Uuid,
    }
    let hash = format!("{:x}", Sha256::digest(token));
    send(None, json!({"op": "init", "hash": hash}))
        .and_then(|response| decode::<Ticket>(response, SMALL))
        .map(|ticket| ticket.id)
        .map_err(|error| error.message())
}

#[derive(Deserialize)]
struct Library {
    plugins: Vec<Plugin>,
}

fn validate(list: Library) -> Result<Vec<Plugin>, Error> {
    let mut ids = HashSet::new();
    if list.plugins.len() > 100
        || list.plugins.iter().any(|p| {
            !ids.insert(p.id)
                || p.version == 0
                || p.updated_at <= 0
                || p.title.trim().is_empty()
                || p.title.encode_utf16().count() > 100
                || p.title.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        })
    {
        return Err(Error::Invalid);
    }
    Ok(list.plugins)
}

pub(super) fn list(token: &[u8; 32]) -> Result<Option<Vec<Plugin>>, Error> {
    let mut response = send(Some(token), json!({"op": "list"}))?;
    if response.status().as_u16() == 202 {
        let value = response
            .body_mut()
            .with_config()
            .limit(SMALL)
            .read_json::<Value>()
            .map_err(|_| Error::Invalid)?;
        return if value == json!({"pending":true}) {
            Ok(None)
        } else {
            Err(Error::Invalid)
        };
    }
    validate(decode(response, LIST)?).map(Some)
}

#[derive(Deserialize)]
pub(super) struct Download {
    #[serde(flatten)]
    pub plugin: Plugin,
    pub source: String,
    pub compiled: String,
    pub sha256: String,
}

impl Download {
    fn check(&self, expected: &Plugin) -> Result<(), Error> {
        if self.plugin.id != expected.id
            || self.plugin.version != expected.version
            || self.plugin.updated_at != expected.updated_at
            || self.plugin.title != expected.title
        {
            return Err(Error::Changed);
        }
        if self.source.trim().is_empty()
            || self.source.contains('\0')
            || self.source.encode_utf16().count() > MAX_SOURCE
            || self.compiled.trim().is_empty()
            || self.compiled.len() > MAX_COMPILED
            || self.sha256 != format!("{:x}", Sha256::digest(&self.compiled))
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

pub(super) fn get(token: &[u8; 32], plugin: &Plugin) -> Result<Download, Error> {
    #[derive(Deserialize)]
    struct Detail {
        plugin: Download,
    }
    let response = send(
        Some(token),
        json!({"op": "get", "id": plugin.id, "version": plugin.version}),
    )?;
    let detail: Detail = decode(response, DOWNLOAD)?;
    detail.plugin.check(plugin)?;
    Ok(detail.plugin)
}

pub(super) fn revoke(token: &[u8; 32]) -> bool {
    match send(Some(token), json!({"op":"revoke"})) {
        Ok(response) => {
            decode::<Value>(response, SMALL).is_ok_and(|value| value == json!({"ok":true}))
        }
        Err(Error::Unauthorized) => true,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_uses_lowercase_hex_and_list_rejects_ambiguous_identity() {
        assert_eq!(bearer(&[0xaf; 32]), format!("Bearer {}", "af".repeat(32)));
        let p = json!({"id":Uuid::new_v4(), "title": "计时器", "version": 1, "updatedAt": 100, "installed": 2});
        let library: Library = serde_json::from_value(json!({"plugins":[p]})).unwrap();
        let list = validate(library).unwrap();
        assert_eq!(list[0].installed, None);
        assert!(validate(serde_json::from_value(json!({"plugins":[p,p]})).unwrap()).is_err());
        for id in [
            "../x",
            "00000000-0000-0000-0000-000000000000",
            "AAAAAAAA-1111-4222-8333-111111111111",
        ] {
            let mut invalid = p.clone();
            invalid["id"] = json!(id);
            assert!(serde_json::from_value::<Plugin>(invalid).is_err());
        }
        for title in ["\n", "多行\n文字", "名称\u{202e}"] {
            let mut invalid = p.clone();
            invalid["title"] = json!(title);
            assert!(
                validate(serde_json::from_value(json!({"plugins":[invalid]})).unwrap()).is_err()
            );
        }
    }

    #[test]
    fn download_must_match_metadata_and_checksum() {
        let compiled = "export default () => '中文'";
        let mut d: Download = serde_json::from_value(json!({
            "id":Uuid::new_v4(), "title":"记分板", "version":2, "updatedAt":500,
            "source":"<Stack />", "compiled":compiled, "sha256":format!("{:x}", Sha256::digest(compiled))
        })).unwrap();
        let expected = d.plugin.clone();
        d.check(&expected).unwrap();
        d.plugin.version = 3;
        assert!(matches!(d.check(&expected), Err(Error::Changed)));
        d.plugin = expected.clone();
        d.plugin.id = Uuid::new_v4();
        assert!(matches!(d.check(&expected), Err(Error::Changed)));
        d.plugin = expected.clone();
        d.compiled.push(' ');
        assert!(matches!(d.check(&expected), Err(Error::Invalid)));
        d.compiled.pop();
        d.source = "x".repeat(MAX_SOURCE + 1);
        assert!(matches!(d.check(&expected), Err(Error::Invalid)));
    }
}
