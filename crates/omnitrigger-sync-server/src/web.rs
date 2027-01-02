//! 仅供同机 Alinko 主站调用。独立端口不接收设备令牌，也不由公网同步路由转发。
use super::{collection_response, commit_status, database, workspace_response, Error, Service};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::HeaderMap,
    response::Response,
    routing::post,
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use omnitrigger_sync::{wheels, Collection, Commit, MAX_BODY_BYTES};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::Deserialize;
use std::{env, net::Ipv4Addr};
use tokio::net::TcpListener;

const CONTEXT: &[u8] = b"alinko:reflex:web:v1\n";
const SIGNATURE: &str = "x-alinko-signature";
const MAX_ENVELOPE: usize = MAX_BODY_BYTES + 4096;

pub(super) async fn configured(
    service: &Service,
) -> Result<Option<(TcpListener, Router)>, Box<dyn std::error::Error>> {
    let Some(path) = env::var_os("OMNITRIGGER_WEB_PUBLIC_KEY") else {
        return Ok(None);
    };
    let key: [u8; 32] = std::fs::read(path)?
        .try_into()
        .map_err(|_| "主站验签公钥需为 32 字节原始 Ed25519 公钥。")?;
    let port = match env::var("OMNITRIGGER_WEB_PORT") {
        Ok(value) => value.parse::<u16>()?,
        Err(env::VarError::NotPresent) => 28765,
        Err(error) => return Err(error.into()),
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    service
        .store
        .init_website()
        .map_err(|_| "主站请求校验初始化失败。")?;
    Ok(Some((listener, router(service.clone(), key))))
}

fn router(service: Service, key: [u8; 32]) -> Router {
    Router::new()
        .route("/internal/workspace", post(handle))
        .layer(DefaultBodyLimit::max(MAX_ENVELOPE))
        .with_state((service, key))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Workspace,
    Gestures,
    Wheels,
}

#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Operation {
    Triggers(Commit),
    Wheels(wheels::Commit),
    #[default]
    #[serde(skip)]
    Read,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    subject: String,
    issued: u64,
    nonce: String,
    collection: Scope,
    #[serde(default)]
    commit: Operation,
}

fn verify(key: [u8; 32], headers: &HeaderMap, body: &[u8]) -> Result<Request, Error> {
    let mut values = headers.get_all(SIGNATURE).iter();
    let value = values.next().ok_or(Error::Unauthorized)?;
    if values.next().is_some() || value.as_bytes().len() != 86 {
        return Err(Error::Unauthorized);
    }
    let signature = URL_SAFE_NO_PAD
        .decode(value.as_bytes())
        .map_err(|_| Error::Unauthorized)?;
    // 先验证原始请求体，禁止把其他主站用途的签名当作配置读写权限。
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&[CONTEXT, body].concat(), &signature)
        .map_err(|_| Error::Unauthorized)?;
    let request: Request = serde_json::from_slice(body).map_err(|_| Error::Invalid)?;
    if request.subject.is_empty()
        || request.subject.len() > 512
        || request.subject.trim() != request.subject
        || request.subject.chars().any(char::is_control)
        || request.nonce.len() != 32
        || !request
            .nonce
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(Error::Invalid);
    }
    Ok(request)
}

async fn handle(
    State((service, key)): State<(Service, [u8; 32])>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Error> {
    database(service, move |store| {
        let request = verify(key, &headers, &body)?;
        let user = store.website_account(&request.subject, &request.nonce, request.issued)?;
        if matches!(request.collection, Scope::Wheels) {
            let update = match request.commit {
                Operation::Read => None,
                Operation::Wheels(commit) => Some(commit),
                Operation::Triggers(_) => return Err(Error::Invalid),
            };
            let (applied, snapshot) = user.layouts(store, update)?;
            Ok(collection_response(
                "wheels",
                commit_status(applied),
                snapshot,
            ))
        } else {
            let collection = if matches!(request.collection, Scope::Gestures) {
                Collection::Gestures
            } else {
                Collection::Basic
            };
            let update = match request.commit {
                Operation::Read => None,
                Operation::Triggers(commit) => Some(commit),
                Operation::Wheels(_) => return Err(Error::Invalid),
            };
            let (applied, snapshot) = user.triggers(store, collection, update)?;
            Ok(workspace_response(
                collection,
                commit_status(applied),
                snapshot,
            ))
        }
    })
    .await
}

#[cfg(test)]
mod tests;
