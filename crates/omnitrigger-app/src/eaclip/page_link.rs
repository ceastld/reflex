//! 在本地核对当前网页或选中的网址。只有明确保存时才向 EaClip 发送链接。
use super::{connect, link_review, root, Host};
use crate::{
    execution::{ExecutionEvent, ExecutionOutcome},
    script_browser::{self, PageUse},
    HitSource, Workspace,
};
use gpui::{Context, WindowHandle};
use omnitrigger_actions::CancellationToken;
use omnitrigger_windows::ScriptTarget;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

mod folders;
mod rpc;
mod selection;
#[cfg(test)]
mod tests;

const SAVED: &str = "已保存为 EaClip 链接收藏。";
const CANCELLED: &str = "已取消收藏网页链接。";
const CLOSED: &str = "未能打开链接核对窗口，未保存。";
const EXPIRED: &str = "链接核对已超时，未保存。";
const CHANGED: &str = "收藏文件夹已变化，未保存。请重新选择。";
const BAD_PAGE: &str = "请在 Chrome 普通窗口中选择可收藏的网页。";
const BAD_TITLE: &str = "标题不能为空，最多 512 个 UTF-16 单元。";
const REVIEW_TIME: Duration = Duration::from_secs(300);

pub(super) struct Prompt {
    pub title: String,
    pub url: String,
    pub request: Sender<Decision>,
    pub folders: Receiver<Result<Vec<Folder>, String>>,
}

pub(super) enum Decision {
    LoadFolders,
    Save {
        title: String,
        parent_id: Option<String>,
    },
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Folder {
    pub id: String,
    pub label: String,
}

fn unsafe_text(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(super) fn valid_title(title: &str) -> bool {
    !title.trim().is_empty()
        && !title.chars().any(unsafe_text)
        && title.trim().encode_utf16().count() <= 512
}

fn valid_url(url: &str) -> bool {
    url.encode_utf16().count() <= 8192
        && !url.chars().any(unsafe_text)
        && script_browser::page::web_address(url)
}

// 在 worker 内保留原网址。界面只能提交标题和选过的文件夹编号。
struct Link<'a> {
    title: &'a str,
    url: &'a str,
    folder: Option<&'a Folder>,
}

trait Store {
    fn folders(&self) -> Result<Vec<Folder>, String>;
    fn add(&self, link: Link<'_>) -> Result<(), String>;
}

fn review(
    store: &impl Store,
    title: String,
    url: String,
    show: Sender<Prompt>,
    token: CancellationToken,
    deadline: Instant,
) -> Result<&'static str, String> {
    if !valid_url(&url) || title.chars().any(unsafe_text) || title.trim().is_empty() {
        return Err(BAD_PAGE.into());
    }
    let (request, commands) = mpsc::channel();
    let (send, folders) = mpsc::channel();
    show.send(Prompt {
        title,
        url: url.clone(),
        request,
        folders,
    })
    .map_err(|_| CLOSED)?;
    let mut loaded = None;
    loop {
        if token.is_cancelled() {
            return Ok(CANCELLED);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(EXPIRED.into());
        }
        let command = match commands.recv_timeout(remaining.min(Duration::from_millis(200))) {
            Ok(value) => value,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(CLOSED.into()),
        };
        match command {
            Decision::Cancel => return Ok(CANCELLED),
            Decision::LoadFolders => {
                let result = loaded.get_or_insert_with(|| store.folders());
                if send.send(result.clone()).is_err() {
                    return Ok(CANCELLED);
                }
            }
            Decision::Save { title, parent_id } => {
                if !valid_title(&title) {
                    return Err(BAD_TITLE.into());
                }
                let folder = if let Some(id) = parent_id {
                    let selected = loaded
                        .as_ref()
                        .and_then(|r| r.as_ref().ok())
                        .and_then(|rows| rows.iter().find(|f| f.id == id))
                        .ok_or(CHANGED)?;
                    if !store.folders()?.contains(selected) {
                        return Err(CHANGED.into());
                    }
                    Some(selected)
                } else {
                    None
                };
                if token.is_cancelled() {
                    return Ok(CANCELLED);
                }
                if Instant::now() >= deadline {
                    return Err(EXPIRED.into());
                }
                store.add(Link {
                    title: title.trim(),
                    url: &url,
                    folder,
                })?;
                return Ok(SAVED);
            }
        }
    }
}

pub(crate) struct Session {
    target: ScriptTarget,
    prompts: Receiver<Prompt>,
    window: Option<WindowHandle<link_review::Review>>,
    cancel: CancellationToken,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Session {
    pub(crate) fn poll(&mut self, cx: &mut Context<Workspace>) {
        if let Ok(prompt) = self.prompts.try_recv() {
            if self.target.ensure_foreground().is_ok() {
                self.window = link_review::open(prompt, cx).ok();
            }
        }
    }
}

pub(crate) fn prepare(
    target: ScriptTarget,
    verb: super::Verb,
) -> (
    Session,
    impl FnOnce() -> Result<&'static str, String> + Send,
) {
    let (show, prompts) = mpsc::channel();
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let run = move || {
        let (host, title, url) = match verb {
            super::Verb::SaveSelectedLink => selection::capture(&target, &token)?,
            super::Verb::SavePageLink => {
                target.ensure_foreground().map_err(|_| BAD_PAGE)?;
                let host = connect(&root()?)?;
                target.ensure_foreground().map_err(|_| BAD_PAGE)?;
                let (title, url) = script_browser::foreground_page(&target, PageUse::Collection)
                    .map_err(|_| BAD_PAGE)?;
                target.ensure_foreground().map_err(|_| BAD_PAGE)?;
                (host, title, url)
            }
            _ => return Err("此动作不支持收藏链接。".into()),
        };
        review(&host, title, url, show, token, Instant::now() + REVIEW_TIME)
    };
    (
        Session {
            target,
            prompts,
            window: None,
            cancel,
        },
        run,
    )
}

impl Workspace {
    pub(crate) fn finish_link_review(&mut self, event: &ExecutionEvent, cx: &mut Context<Self>) {
        let Some((invocation, source, session)) = &self.link_review else {
            return;
        };
        if *invocation != event.invocation_id {
            return;
        }
        let message = match &event.outcome {
            ExecutionOutcome::HostReply(Ok(message)) => (*message != CANCELLED).then_some(*message),
            ExecutionOutcome::HostReply(Err(message)) if !matches!(source, HitSource::Search) => {
                Some(message.as_str())
            }
            ExecutionOutcome::HostReply(Err(_)) | ExecutionOutcome::Failed { .. } => None,
            _ => return,
        };
        let source = *source;
        if let Some(window) = session.window {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        self.link_review = None;
        if let Some(message) = message {
            self.show_toast(Vec::new(), message.into(), source, cx);
        }
    }
}
