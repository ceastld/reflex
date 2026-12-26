//! 每次动作只能持有自己的一个窗口。每一帧等待一次事件，回调在脚本进程执行。
mod render;

use super::{text_valid, UiRequest, Waiting, BROKER, POLL};
use gpui::{
    prelude::*, px, size, App, Bounds, Context, FocusHandle, ScrollHandle, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions,
};
use omnitrigger_actions::{ActionError, CancellationToken};
use omnitrigger_windows::ScriptTargetSnapshot;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    time::Instant,
};

fn fault(code: &str, message: &str) -> ActionError {
    let mut error = ActionError::new(code, message);
    error.method = Some("ui.render_frame".into());
    error.effect_state = Some("not_started".into());
    error
}

fn unavailable() -> ActionError {
    fault(
        "ui_unavailable",
        "请在 Reflex 桌面端运行动作，或给 --run-action 加上 --with-ui。",
    )
}

fn busy() -> ActionError {
    fault("ui_busy", "请先完成或关闭当前交互窗口。")
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
enum Kind {
    Stack,
    Row,
    H1,
    H2,
    H3,
    Text,
    Pill,
    Link,
    Card,
    CardBody,
    CardHeader,
    Divider,
    Code,
    Checkbox,
    Button,
    Literal,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Tone {
    Default,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    kind: Kind,
    #[serde(default)]
    children: Vec<Node>,
    #[serde(default)]
    text: String,
    id: Option<u32>,
    #[serde(default)]
    checked: bool,
    #[serde(default)]
    disabled: bool,
    gap: Option<u8>,
    tone: Option<Tone>,
    href: Option<String>,
}

impl Node {
    fn valid(
        &self,
        depth: usize,
        count: &mut usize,
        ids: &mut HashSet<u32>,
        inside_control: bool,
    ) -> bool {
        use Kind::*;
        *count += 1;
        let control = matches!(self.kind, Checkbox | Button | Link);
        if depth > 24
            || *count > 512
            || (inside_control && control)
            || self.gap.is_some_and(|gap| {
                gap > 48 || !matches!(self.kind, Stack | Row | Card | CardBody | CardHeader)
            })
            || (self.disabled && !control)
            || (self.checked && self.kind != Checkbox)
            || (self.id.is_some() != (control && !self.disabled))
            || self.id.is_some_and(|id| id == 0 || !ids.insert(id))
            || (!self.text.is_empty() && self.kind != Literal)
            || self
                .text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || (matches!(self.kind, Literal | Divider) && !self.children.is_empty())
            || (self.kind == Link) != self.href.is_some()
        {
            return false;
        }
        if let Some(href) = &self.href {
            if !text_valid(href, 2048)
                || !url::Url::parse(href).is_ok_and(|u| {
                    matches!(u.scheme(), "https" | "http")
                        && u.host().is_some()
                        && u.username().is_empty()
                        && u.password().is_none()
                })
            {
                return false;
            }
        }
        self.children
            .iter()
            .all(|child| child.valid(depth + 1, count, ids, inside_control || control))
    }

    fn contains_control(&self, id: u32) -> bool {
        self.id == Some(id) || self.children.iter().any(|node| node.contains_control(id))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    title: String,
    root: Node,
}

impl View {
    fn parse(params: Value) -> Result<Self, ActionError> {
        let invalid = || {
            fault("invalid_input", "界面组件或属性无效。每帧最多 48 KiB、512 个节点、24 层，交互控件不可嵌套或重复使用编号。")
        };
        if serde_json::to_vec(&params).map_err(|_| invalid())?.len() > 48 * 1024 {
            return Err(invalid());
        }
        let view: Self = serde_json::from_value(params).map_err(|_| invalid())?;
        if !text_valid(&view.title, 128) || !view.root.valid(1, &mut 0, &mut HashSet::new(), false)
        {
            return Err(invalid());
        }
        Ok(view)
    }
}

pub(super) struct Frame {
    view: View,
    abandoned: Arc<AtomicBool>,
    response: SyncSender<Value>,
    target: Option<ScriptTargetSnapshot>,
}

// 与动作宿主同寿命。脚本在回调中崩溃或未发 close 时，Waiting::drop 也会回收窗口。
#[derive(Default)]
pub(super) struct Session(Mutex<Option<Waiting>>);

impl Session {
    pub(super) fn submit(
        &self,
        params: Value,
        cancellation: &CancellationToken,
        deadline: Instant,
        target: Option<ScriptTargetSnapshot>,
    ) -> Result<Value, ActionError> {
        self.submit_to(params, cancellation, deadline, target, || {
            BROKER
                .get()
                .and_then(|b| b.lock().ok()?.clone())
                .ok_or_else(unavailable)
        })
    }

    fn submit_to(
        &self,
        params: Value,
        cancellation: &CancellationToken,
        deadline: Instant,
        target: Option<ScriptTargetSnapshot>,
        broker: impl FnOnce() -> Result<super::Broker, ActionError>,
    ) -> Result<Value, ActionError> {
        let mut slot = self.0.try_lock().map_err(|_| busy())?;
        let previous = slot.take();
        let check = || {
            if cancellation.is_cancelled() {
                Err(fault("cancelled", "动作已取消。"))
            } else if Instant::now() >= deadline {
                Err(fault("timeout", "动作超过运行时限。"))
            } else {
                Ok(())
            }
        };
        check()?;
        // 关闭和按钮的异步回调可能交错。用户先关闭时，不让迟到的确认覆盖取消。
        if previous
            .as_ref()
            .is_some_and(|waiting| waiting.abandoned.load(Ordering::Acquire))
        {
            return Ok(json!({"status":"cancelled"}));
        }
        if params == json!({"close":true}) {
            return Ok(json!({"status":"closed"}));
        }
        let view = View::parse(params)?;
        let broker = broker()?;
        let waiting = match previous {
            Some(waiting) => waiting,
            None => {
                broker
                    .busy
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .map_err(|_| busy())?;
                Waiting {
                    abandoned: Arc::new(AtomicBool::new(false)),
                    busy: broker.busy,
                }
            }
        };
        let (response, receiver) = mpsc::sync_channel(1);
        broker
            .sender
            .try_send(UiRequest::Panel(Box::new(Frame {
                view,
                abandoned: waiting.abandoned.clone(),
                response,
                target,
            })))
            .map_err(|_| busy())?;
        loop {
            check()?;
            match receiver
                .recv_timeout(POLL.min(deadline.saturating_duration_since(Instant::now())))
            {
                Ok(event) => {
                    check()?;
                    if event["status"] == "event" {
                        *slot = Some(waiting);
                    }
                    return Ok(event);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(unavailable()),
            }
        }
    }
}

type Activation = (isize, Option<ScriptTargetSnapshot>, Arc<AtomicBool>);
#[derive(Default)]
pub(super) struct Active(Option<(WindowHandle<Panel>, Arc<AtomicBool>)>);

impl Active {
    pub(super) fn reap(&mut self, cx: &mut App) {
        if self
            .0
            .as_ref()
            .is_some_and(|(_, gone)| gone.load(Ordering::Acquire))
        {
            if let Some((handle, _)) = self.0.take() {
                let _ = handle.update(cx, |this, window, _| this.dismiss(window));
            }
        }
    }

    pub(super) fn present(&mut self, frame: Frame, cx: &mut App) -> Option<Activation> {
        self.reap(cx);
        if frame.abandoned.load(Ordering::Acquire) {
            let _ = frame.response.try_send(json!({"status":"cancelled"}));
            return None;
        }
        if let Some((handle, owner)) = &self.0 {
            if Arc::ptr_eq(owner, &frame.abandoned) {
                let _ = handle.update(cx, |this, window, cx| {
                    window.set_window_title(&format!("{} · Reflex", frame.view.title));
                    this.root = frame.view.root;
                    this.selected = this.selected.filter(|&id| this.root.contains_control(id));
                    this.response = frame.response;
                    this.pending = false;
                    cx.notify();
                });
            }
            return None;
        }
        let target = frame.target;
        let abandoned = frame.abandoned.clone();
        let bounds = Bounds::centered(None, size(px(700.), px(620.)), cx);
        let mut hwnd = None;
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(format!("{} · Reflex", frame.view.title).into()),
                        ..Default::default()
                    }),
                    window_min_size: Some(size(px(350.), px(240.))),
                    app_id: Some("OmniTrigger.ScriptPanel".into()),
                    ..Default::default()
                },
                |window, cx| {
                    hwnd = HasWindowHandle::window_handle(&*window)
                        .ok()
                        .and_then(|handle| match handle.as_raw() {
                            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                            _ => None,
                        });
                    cx.new(|cx| Panel::new(frame, window, cx))
                },
            )
            .ok()?;
        self.0 = Some((handle, abandoned.clone()));
        hwnd.map(|hwnd| (hwnd, target, abandoned))
    }
}

struct Panel {
    root: Node,
    focus: FocusHandle,
    scroll: ScrollHandle,
    pending: bool,
    selected: Option<u32>,
    reveal_selection: bool,
    response: SyncSender<Value>,
    abandoned: Arc<AtomicBool>,
    target: Option<ScriptTargetSnapshot>,
}

impl Panel {
    fn new(frame: Frame, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = closing.update(cx, |this, _| this.dismiss(window));
            false
        });
        Self {
            root: frame.view.root,
            focus,
            scroll: ScrollHandle::new(),
            pending: false,
            selected: None,
            reveal_selection: false,
            response: frame.response,
            abandoned: frame.abandoned,
            target: frame.target,
        }
    }

    fn activate(&mut self, id: u32, _: &mut Window, cx: &mut Context<Self>) {
        if self.pending || self.abandoned.load(Ordering::Acquire) || !self.root.contains_control(id)
        {
            return;
        }
        self.pending = true;
        let _ = self.response.try_send(json!({"status":"event","id":id}));
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window) {
        self.abandoned.store(true, Ordering::Release);
        if let (Ok(handle), Some(snapshot)) =
            (HasWindowHandle::window_handle(&*window), self.target)
        {
            if let (RawWindowHandle::Win32(hwnd), Ok(target)) = (
                handle.as_raw(),
                omnitrigger_windows::ScriptTarget::from_snapshot(snapshot),
            ) {
                let _ = target.restore_foreground_if(hwnd.hwnd.get());
            }
        }
        window.remove_window();
        let _ = self.response.try_send(json!({"status":"cancelled"}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script_ui::Broker;
    use std::time::Duration;

    fn view(root: Value) -> Value {
        json!({"title":"验证", "root":root})
    }

    #[test]
    fn only_bounded_valid_trees_reach_the_window() {
        let link = json!({"kind":"Link","id":1,"href":"https://example.org"});
        let card =
            json!({"kind":"Card","children":[link,{"kind":"Checkbox","id":2,"checked":true}]});
        assert!(View::parse(view(card.clone()))
            .unwrap()
            .root
            .contains_control(2));
        for root in [
            json!({"kind":"Button", "id":0}),
            json!({"kind":"Button", "disabled":true, "id":3}),
            json!({"kind":"Text", "id":1}),
            json!({"kind":"Stack", "gap":49}),
            json!({"kind":"Stack", "children":[card, link]}),
            json!({"kind":"Checkbox", "id":2, "children":[link]}),
            json!({"kind":"Link", "id":1, "href":"file:///C:/example.exe"}),
            json!({"kind":"Link", "id":1, "href":"https://user:pw@example.org"}),
            json!({"kind":"Literal", "text":"a".repeat(48*1024)}),
            json!({"kind":"Stack","children":vec![json!({"kind":"Divider"});512]}),
            json!({"kind":"Text","html":"<div/>"}),
        ] {
            assert_eq!(View::parse(view(root)).unwrap_err().code, "invalid_input");
        }
        let mut node = json!({"kind":"Text"});
        for _ in 1..24 {
            node = json!({"kind":"Stack","children":[node]});
        }
        assert!(View::parse(view(node.clone())).is_ok());
        assert!(View::parse(view(json!({"kind":"Card","children":[node]}))).is_err());
    }

    #[test]
    fn dismiss_during_callback_wins_over_a_late_close_or_redraw() {
        for request in [json!({"close":true}), view(json!({"kind":"Stack"}))] {
            let busy = Arc::new(AtomicBool::new(true));
            let session = Session(Mutex::new(Some(Waiting {
                abandoned: Arc::new(AtomicBool::new(true)),
                busy: busy.clone(),
            })));
            let result = session.submit_to(
                request,
                &CancellationToken::new(),
                Instant::now() + Duration::from_secs(1),
                None,
                || panic!("取消后不再送帧"),
            );
            assert_eq!(result.unwrap()["status"], "cancelled");
            assert!(!busy.load(Ordering::Acquire));
        }
    }

    #[test]
    fn window_is_owned_across_frames_and_released_on_exit_or_cancellation() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let broker = Broker {
            sender,
            busy: Arc::new(AtomicBool::new(false)),
            workspace: Arc::new(Mutex::new(None)),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let cancel = CancellationToken::new();
        let send = |session: &Session| {
            session.submit_to(
                view(json!({"kind":"Button","id":1})),
                &cancel,
                deadline,
                None,
                || Ok(broker.clone()),
            )
        };
        let frame = || match receiver.recv_timeout(Duration::from_secs(2)).unwrap() {
            UiRequest::Panel(frame) => frame,
            _ => panic!("收到非交互界面请求"),
        };
        let first = Session::default();
        std::thread::scope(|scope| {
            let action = scope.spawn(|| send(&first));
            let initial = frame();
            assert_eq!(send(&Session::default()).unwrap_err().code, "ui_busy");
            initial
                .response
                .send(json!({"status":"event","id":1}))
                .unwrap();
            assert_eq!(action.join().unwrap().unwrap()["id"], 1);
            assert!(broker.busy.load(Ordering::Acquire));
            let update = scope.spawn(|| send(&first));
            let next = frame();
            assert!(Arc::ptr_eq(&initial.abandoned, &next.abandoned));
            cancel.cancel();
            assert_eq!(update.join().unwrap().unwrap_err().code, "cancelled");
            assert!(initial.abandoned.load(Ordering::Acquire));
            assert!(!broker.busy.load(Ordering::Acquire));
        });
    }
}
