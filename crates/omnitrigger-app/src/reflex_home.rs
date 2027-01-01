//! 从需求到可复用的本地操作。外部助手只能提交方案，确认由当前窗口完成。
use super::*;
use serde_json::json;
use settings::reflex::{self, Preview, Request};
mod author;
mod direct;
pub(crate) use direct::routes;
pub(crate) use direct::WheelTrial;
mod effects;
mod gestures;
mod notices;
mod paste;
mod search_switch;
#[cfg(test)]
mod tests;

pub(super) struct Home {
    input: Entity<MessageInput>,
    draft: Option<Preview>,
    // 勾选和收藏方式共用一个快照，均按原行号记录，仅在本窗口内有效。
    route_picks: std::rc::Rc<routes::Picks>,
    // 快选前的勾选只留在当前页面，返回时连同逐格选择的收藏方式一并还原。
    route_previous: Option<std::rc::Rc<routes::Picks>>,
    // 载入时生成可直连的组合和补选数量，避免逐帧扫描轮盘。
    route_quick: Option<std::rc::Rc<routes::Picks>>,
    // 快选页的显示范围和临时取消项。切换应用后仍可回到之前的勾选。
    route_filter: routes::QuickFilter,
    pub(super) wheel_trial: Option<std::rc::Rc<WheelTrial>>,
    // 清空旧设置入口只能由单独的核对页提交，不能跨刷新复用。
    settings_cleanup: Option<std::rc::Rc<routes::SettingsCleanup>>,
    route_extra_count: usize,
    // 仅在内存中保留可直接核对的轮盘和上一批尚未处理的原格。
    local_routes: Vec<std::rc::Rc<direct::Local>>,
    route_continue: Option<std::rc::Rc<direct::Local>>,
    wheel_batch: Option<direct::Review>,
    wheel_undo: Option<std::rc::Rc<direct::Undo>>,
    invalid: Option<String>,
    notice: Option<String>,
    has_undo: bool,
    edit: Option<(Binding, String)>,
    job: Option<author::Job>,
    include_packages: bool,
    pub trial: Option<Trial>,
    practice: Option<Box<gestures::Practice>>,
    recent_gesture: gestures::Recent,
    notice_review: Option<notices::Review>,
    // 试画和整理提示均不使用首页已填写的需求，保存或撤销时保留输入。
    preserve_input: bool,
    expanded: bool,
    limit: usize,
    scroll: gpui::ScrollHandle,
}

pub(super) struct Trial {
    started: Instant,
    targets: HashMap<u64, u64>,
}

impl Home {
    pub fn new(cx: &mut Context<Workspace>) -> Self {
        let input = cx.new(|cx| {
            let mut input = MessageInput::new(cx).with_character_limit(1000);
            input.set_placeholder("例如，按 CapsLock + J，复制选中文字并打开其中的网址");
            input
        });
        Self {
            input,
            draft: None,
            route_picks: Default::default(),
            route_previous: None,
            route_quick: None,
            route_filter: Default::default(),
            wheel_trial: None,
            settings_cleanup: None,
            route_extra_count: 0,
            local_routes: Vec::new(),
            route_continue: None,
            wheel_batch: None,
            wheel_undo: None,
            invalid: None,
            notice: None,
            has_undo: false,
            edit: None,
            job: None,
            include_packages: true,
            trial: None,
            practice: None,
            recent_gesture: Default::default(),
            notice_review: None,
            preserve_input: false,
            expanded: false,
            limit: 12,
            scroll: gpui::ScrollHandle::new(),
        }
    }
}

const SAMPLES: [(&str, &str, Icon); 3] = [
    ("切换标签页", "浏览器内 · 侧键 + 滚轮", Icon::Browser),
    ("移动光标", "按住 CapsLock + I J K L", Icon::Keyboard),
    ("调节音量", "屏幕上边缘 · 滚轮", Icon::Speaker),
];

const INCOGNITO_PACKAGE: &str = "examples.browser-incognito";
fn is_incognito(call: &omnitrigger_actions::ActionCall) -> bool {
    call.package_id == INCOGNITO_PACKAGE
        && call.action_id == "open-current-tab"
        && call.action_version == 1
}

fn sample(index: usize) -> Request {
    let changes = match index {
        0 => [("上一标签页", "wheel_up", vec![162,160,9]), ("下一标签页", "wheel_down", vec![162,9])]
            .into_iter().map(|(name,wheel,keys)|json!({
                "message":name, "enabled":true, "held":[{"kind":"x1"}],
                "activation":{"kind":wheel}, "process_scope":{"allow":["chrome","msedge","firefox"]},
                "action":{"kind":"send_shortcut","keys":keys}
            })).collect(),
        1 => [("上",73,38),("左",74,37),("下",75,40),("右",76,39)]
            .into_iter().map(|(dir,key,arrow)|json!({
                "message":format!("光标向{dir}"), "enabled":true, "held":[{"kind":"key","value":20}],
                "activation":{"kind":"press","value":{"kind":"key","value":key}},
                "action":{"kind":"send_shortcut","keys":[arrow]}
            })).collect(),
        _ => [("增大音量","wheel_up",5),("减小音量","wheel_down",-5)]
            .into_iter().map(|(name,wheel,delta)|json!({
                "message":name, "enabled":true, "held":[],
                "conditions":[{"kind":"pointer_region","region":{"kind":"screen_edge","edge":"top","thickness_px":8}}],
                "activation":{"kind":wheel},
                "action":{"kind":"adjust_system","target":"volume","delta_percent":delta}
            })).collect(),
    };
    Request {
        title: SAMPLES[index].0.into(),
        base: None,
        changes,
    }
}

impl Workspace {
    pub(crate) fn home_changes_pending(&self) -> bool {
        self.home.draft.is_some()
            || self.home.invalid.is_some()
            || self.home.edit.is_some()
            || self.home.job.is_some()
            || self.home.trial.is_some()
            || self.home.notice_review.is_some()
            || self.home.settings_cleanup.is_some()
            || self.reviewing_home_wheel()
    }

    pub(crate) fn reviewing_home_wheel(&self) -> bool {
        self.home.wheel_batch.is_some() || self.home.wheel_trial.is_some()
    }

    fn home_idle(&self) -> bool {
        self.page == Page::Home
            && !self.recording
            && self.home.job.is_none()
            && self.home.edit.is_none()
            && self.home.trial.is_none()
            && self.home.notice_review.is_none()
            && self.home.draft.is_none()
            && self.home.wheel_batch.is_none()
            && self.home.invalid.is_none()
    }

    fn paste_home(&mut self, cx: &mut Context<Self>) {
        if !self.home_idle() {
            return;
        }
        if !self.home.input.read(cx).text_ref().is_empty() {
            self.home.notice = Some("请先处理或清空输入框里的需求，再粘贴方案。".into());
        } else {
            let text = cx.read_from_clipboard().and_then(|item| item.text());
            match paste::request(text.as_deref().unwrap_or_default()) {
                Ok(request) => return self.stage_home(request, cx),
                Err(reason) => self.home.notice = Some(reason.into()),
            }
        }
        cx.notify();
    }

    pub(super) fn reload_home(&mut self, cx: &mut Context<Self>) {
        self.stop_wheel_trial(cx);
        self.finish_trial();
        self.home.settings_cleanup = None;
        self.home.wheel_batch = None;
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        self.home.expanded = false;
        self.home.invalid = None;
        self.home.notice = None;
        self.home.has_undo = reflex::has_undo(&settings::path());
        let next = match reflex::pending(&settings::path(), false) {
            Ok(value) => value,
            Err(e) => {
                self.home.invalid = Some(e);
                None
            }
        };
        if !self
            .home
            .draft
            .as_ref()
            .zip(next.as_ref())
            .is_some_and(|(old, new)| old.same_route_proposal(new))
        {
            self.home.route_picks = Default::default();
            self.home.route_previous = None;
        }
        let (count, quick) = next
            .as_ref()
            .and_then(|draft| draft.routes.as_deref())
            .map_or((0, None), |change| self.route_options(change));
        if self.home.route_previous.is_some() && self.home.route_quick != quick {
            self.home.route_previous = None;
            self.home.route_picks = Default::default();
            self.home.notice = Some("可直连的格子发生变化，请重新核对。".into());
        }
        self.home.route_extra_count = count;
        if self.home.route_previous.is_none() {
            self.home.route_filter = Default::default();
        }
        self.home.route_quick = quick;
        self.home.preserve_input &= next.is_some();
        self.home.draft = next;
        self.refresh_local_routes();
        cx.notify();
    }

    fn stage_home(&mut self, mut request: Request, cx: &mut Context<Self>) {
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        if request.has_routes() {
            self.home.notice =
                Some("轮盘直连需要从本机读取布局并提交，请用 --reflex wheel-routes 核对。".into());
            cx.notify();
            return;
        }
        if let Some((_, base)) = &self.home.edit {
            request.base = Some(base.clone());
        }
        match reflex::stage_checked(&settings::path(), request, true, |call| {
            self.package_unavailable_reason(call)
        }) {
            Ok(preview) => {
                self.home.preserve_input =
                    self.home.practice.is_some() || self.home.notice_review.is_some();
                self.home.notice_review = None;
                self.home.practice = None;
                self.home.draft = Some(preview);
                self.home.invalid = None;
                self.home.notice = None;
                self.home.expanded = false;
            }
            Err(e) => {
                let reason = match (self.home.practice.is_some(), e.conflict) {
                    (true, Some([a, b])) => {
                        let label = |id| {
                            self.binding(id).map_or_else(
                                || "这笔新画法".to_owned(),
                                |item| format!("「{}」#{id}", item.message),
                            )
                        };
                        format!("{} 和 {} 的手势冲突，请换个画法。", label(a), label(b))
                    }
                    _ => e.reason,
                };
                if let Some(pad) = &mut self.home.practice {
                    pad.issue = Some(reason);
                } else {
                    self.home.notice = Some(reason);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn poll_home(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.home.job {
            match job.result.try_recv() {
                Ok(result) => {
                    self.home.job = None;
                    match result {
                        Ok(request) => self.stage_home(request, cx),
                        Err(e) => self.home.notice = Some(e),
                    }
                    cx.notify();
                }
                Err(TryRecvError::Disconnected) => {
                    self.home.job = None;
                    self.home.notice = Some("生成进程已结束，请重新尝试。".into());
                    cx.notify();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.home.trial.as_ref().is_some_and(|t| {
            t.started.elapsed() >= Duration::from_secs(15)
                || self.listener() != Listener::Listening
                || self.page != Page::Home
        }) {
            self.finish_trial();
            self.home.notice = Some("试按已结束，原有配置继续生效。".into());
            cx.notify();
        }
    }

    fn edit_home(&mut self, id: u64, cx: &mut Context<Self>) {
        match reflex::for_edit(&settings::path(), id, self.triggers.bindings()) {
            Ok(value) => {
                self.home.edit = Some(value);
                self.home.scroll.set_offset(point(px(0.), px(0.)));
                self.home
                    .input
                    .update(cx, |input, cx| input.set_text("", cx));
                self.home.notice = None;
            }
            Err(e) => self.home.notice = Some(e),
        }
        cx.notify();
    }

    fn author_home(&mut self, copy: bool, cx: &mut Context<Self>) {
        let text = self.home.input.read(cx).text();
        let text = text.trim();
        let edit = self.home.edit.as_ref().map(|(b, _)| b);
        if copy {
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("omnitrigger.exe"));
            let config = settings::path();
            let target = edit
                .map(|b| format!("请修改编号 #{}，先用 get 读取原文和 base。", b.spec.id))
                .unwrap_or_default();
            let packages = if self.home.include_packages {
                "需要已有动作时用同一配置运行 --list-package-actions，按返回的 call 用 --check-action 核对，不要编造参数。"
            } else {
                "不要查询动作库或新增动作包调用。"
            };
            let msg=format!("请用 Reflex 为我定制 Windows 操作。{target}\n需求：{text}\n程序路径：{}\n配置路径：{}\n使用 PowerShell 在 --reflex 前传 --config 和上述配置路径。先用 --reflex guide 读取协议并用 list 查重。{packages}一次触发的连续步骤用同一个 local。没有指定触发方式时先询问。把 UTF-8 方案写入临时文件，先 check 文件，再 propose 文件，结果用管道读取。不要直接改配置、执行动作或替我确认。",exe.display(),config.display());
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(msg));
            self.home.notice = Some(
                "已复制需求、程序和配置路径。粘贴到能操作本机的 AI 助手，补充需求后发送。".into(),
            );
        } else if text.is_empty() {
            self.home.notice = Some("先写下想做的事和触发方式。".into());
        } else {
            let installed = if self.home.include_packages {
                author::installed(text, &self.action_service.catalog().actions, |call| {
                    // 新方案用浏览器预设。编辑已有无痕动作包时，由 existing 保留版本和参数。
                    !is_incognito(call) && self.package_unavailable_reason(call).is_none()
                })
            } else {
                Vec::new()
            };
            match author::start(text, edit, installed) {
                Ok(job) => {
                    self.home.job = Some(job);
                    self.home.notice = None;
                }
                Err(e) => self.home.notice = Some(e),
            }
        }
        cx.notify();
    }

    pub(super) fn finish_trial(&mut self) {
        self.home.practice = None;
        self.home.notice_review = None;
        if self.home.trial.take().is_some() {
            self.sync_bindings();
        }
    }

    pub(super) fn preview_hit(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let Some(trial) = &self.home.trial else {
            return false;
        };
        let Some(binding) = trial
            .targets
            .get(&id)
            .and_then(|&id| self.home.draft.as_ref()?.after(id))
        else {
            return false;
        };
        let message = format!("试按成功 · {}", action_detail(&binding.action));
        let caps = caps_for(&binding.spec);
        self.finish_trial();
        self.home.notice = Some(format!("{message}。没有执行新动作。"));
        self.show_toast(caps, message, HitSource::Preview, cx);
        cx.notify();
        true
    }

    fn try_home(&mut self) -> Result<(), String> {
        if self.listener() != Listener::Listening {
            return Err("试按需要开启日常监听。".into());
        }
        let preview = self.home.draft.as_ref().ok_or("请刷新方案。")?;
        if preview.routes.is_some() {
            return Err("轮盘直连不改变快捷键，无需试按。".into());
        }
        preview.verify(self.triggers.bindings())?;
        let mut targets = HashMap::new();
        // 临时编号不落盘，也不分配给任何动作。结束后到达的迟发事件无法执行已保存动作。
        let mut next = u64::MAX;
        for b in &preview.next {
            if !b.enabled {
                continue;
            }
            let spec = &b.spec;
            if preview.ids.contains(&spec.id) {
                if matches!(
                    spec.activation,
                    Activation::Gesture { .. } | Activation::Drag { .. }
                ) {
                    return Err("手势与拖拽请在保存后验证，随时可以撤销。".into());
                }
                while self.binding(next).is_some()
                    || preview.after(next).is_some()
                    || self.wheel_runtime_ids.values().any(|v| *v == next)
                {
                    next -= 1;
                }
                targets.insert(next, spec.id);
                next -= 1;
            }
        }
        if targets.is_empty() {
            return Err("没有可以试按的启用项。".into());
        }
        let (bindings, fallback_policy) = crate::service::listener_specs(
            &preview.next,
            |action| self.action_available(action),
            &targets,
        );
        omnitrigger_core::Engine::new(bindings.clone()).map_err(|e| e.to_string())?;
        if self.send(BackendCommand::SetTriggerConfiguration {
            bindings,
            gesture_misses: None,
            fallback_policy,
            excluded_applications: self.excluded_applications.saved().clone(),
        }) {
            self.home.trial = Some(Trial {
                started: Instant::now(),
                targets,
            });
            self.home.notice = None;
        }
        Ok(())
    }

    fn confirm_home(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.finish_trial();
        let preview = self.home.draft.as_ref().ok_or("请重新加载方案。")?;
        if preview.routes.is_some() {
            return Err("请在轮盘直连方案中确认。".into());
        }
        if self.recording || self.home.job.is_some() {
            return Err("请等待当前任务结束。".into());
        }
        for &id in &preview.ids {
            if let Some(binding) = preview.after(id).filter(|b| b.enabled) {
                if let Some(e) = self.action_unavailable_reason(&binding.action) {
                    return Err(e);
                }
            }
        }
        let snapshot = settings::load_trigger_configuration(&settings::path(), true)?;
        let plan = self.prepare_binding_reload(&preview.next, &snapshot.scenes, None, true, cx)?;
        let warning = preview.commit(&settings::path(), self.triggers.bindings())?;
        let preview = self.home.draft.take().unwrap();
        self.finish_binding_reload(
            preview.next,
            snapshot.scenes,
            snapshot.excluded_applications,
            None,
            plan,
            cx,
        );
        self.home.has_undo = reflex::has_undo(&settings::path());
        self.home.edit = None;
        if !std::mem::take(&mut self.home.preserve_input) && !preview.undo {
            self.home
                .input
                .update(cx, |input, cx| input.set_text("", cx));
        }
        self.home.notice = Some(warning.unwrap_or_else(|| {
            format!(
                "{}「{}」{}",
                if preview.undo {
                    "已撤销"
                } else {
                    "已保存"
                },
                preview.title,
                if self.listener() == Listener::Listening {
                    "。"
                } else {
                    "，当前未监听。"
                }
            )
        }));
        Ok(())
    }

    fn home_review(&self, preview: &Preview, cx: &mut Context<Self>) -> Div {
        if let Some(change) = &preview.routes {
            return self.route_review(&preview.title, change, cx);
        }
        let undo = preview.undo;
        let trial = self.home.trial.is_some();
        let details = self.home.expanded;
        let gestures = gestures::has_gestures(preview);
        let disabling = preview.ids.iter().all(|&id| {
            self.binding(id).is_some_and(|old| old.enabled)
                && preview.after(id).is_some_and(|item| !item.enabled)
        });
        let matches = self.practice_matches();
        let can_pick = self.can_pick_practice();
        let mut rows = div().flex().flex_col().gap(px(10.));
        for &id in &preview.ids {
            let old = self.binding(id);
            let new = preview.after(id);
            let Some(item) = new.or(old) else { continue };
            let label = match (old, new) {
                (_, None) => "移除",
                (None, _) => "新增",
                (Some(before), Some(after)) if before.enabled && !after.enabled => "停用",
                (Some(before), Some(after)) if !before.enabled && after.enabled => "启用",
                _ => "修改",
            };
            let mut row = div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(6.))
                .py(px(10.))
                .border_t_1()
                .border_color(rgb(theme::DIVIDER))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(pill(label, theme::ACCENT))
                        .child(gestures::trigger(item, 46.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(item.message.clone()),
                        )
                        .children(gestures::badge(&matches, id))
                        .when(can_pick && new.is_some_and(gestures::enabled), |row| {
                            row.child(self.practice_target_button(item, cx))
                        }),
                )
                .child(detail_line(describe(item), theme::TEXT_SOFT));
            if let (Some(before), Some(_)) = (old, new) {
                row = row.child(gestures::previous(before, item));
            } else if old.is_none() {
                row = row.children(gestures::retained_strokes(preview, item));
            }
            let mut show_action = matches!(
                item.action,
                ActionSpec::Command(_) | ActionSpec::External(_) | ActionSpec::Plugin(_)
            );
            if let Some(version) = search_switch::replacement(old, new) {
                show_action = false;
                row = row.child(detail_line(
                    format!("改用日常 EaClip 聚合搜索，保留原组合与范围。此快捷键不再启动 {version} 独立副本，不会删除旧程序或迁移数据。"),
                    theme::TEXT,
                ));
            }
            if new.is_none() || !item.enabled {
                show_action = false;
            } else if let ActionSpec::Invoke(call) = &item.action {
                let entry = self.action_service.catalog().actions.iter().find(|entry| {
                    entry.package_id == call.package_id
                        && entry.definition.id == call.action_id
                        && entry.definition.version == call.action_version
                });
                if let Some(entry) = entry {
                    row = row.child(detail_line(
                        format!(
                            "运行「{} / {}」",
                            entry.package_name, entry.definition.title
                        ),
                        theme::TEXT,
                    ));
                }
                if is_incognito(call) {
                    row = row.child(detail_line(
                        "在无痕窗口重新打开当前网页，保留原标签页。需要连接 Chrome 扩展，复用已有窗口还需允许扩展在无痕模式下运行。",
                        theme::TEXT_SOFT,
                    ));
                }
                row = row.child(detail_line(
                    "动作包会运行本机代码，请确认来源可信。",
                    theme::RECORD,
                ));
                show_action =
                    entry.is_none() || call.input.as_object().is_none_or(|input| !input.is_empty());
            } else {
                let steps = effects::steps(&item.action);
                show_action |= steps.is_empty() && matches!(item.action, ActionSpec::Browser(_));
                for (index, line) in steps.into_iter().enumerate() {
                    let label = if matches!(item.action, ActionSpec::Local(_)) {
                        format!("{}. {line}", index + 1)
                    } else {
                        line
                    };
                    row = row.child(detail_line(label, theme::TEXT));
                }
            }
            if let Some(reason) = new
                .filter(|binding| binding.enabled)
                .and_then(|binding| self.action_unavailable_reason(&binding.action))
            {
                row = row.child(detail_line(reason, theme::DANGER));
            }
            if details || show_action {
                let data = if details {
                    reflex::binding_value(item)
                } else {
                    json!(item.action)
                };
                row = row.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child(data.to_string()),
                );
            }
            rows = rows.child(row);
        }
        let mut controls = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                button(
                    "home-discard",
                    if undo { "取消" } else { "放弃方案" },
                    Tone::Ghost,
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.finish_trial();
                    if !undo {
                        if let Err(e) = reflex::discard(&settings::path(), this.home.draft.as_ref())
                        {
                            this.home.notice = Some(e);
                            cx.notify();
                            return;
                        }
                    }
                    this.reload_home(cx)
                })),
            )
            .child(
                button(
                    "home-details",
                    if details {
                        "收起参数"
                    } else {
                        "查看参数"
                    },
                    Tone::Ghost,
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.home.expanded = !this.home.expanded;
                    cx.notify()
                })),
            )
            .child(div().flex_1());
        if !undo && !gestures && !disabling && self.listener() == Listener::Listening {
            controls = controls.child(
                button(
                    "home-try",
                    if trial {
                        "停止试按"
                    } else {
                        "试按 15 秒"
                    },
                    Tone::Secondary,
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if trial {
                        this.finish_trial()
                    } else if let Err(e) = this.try_home() {
                        this.home.notice = Some(e)
                    }
                    cx.notify();
                })),
            );
        }
        controls = controls.child(
            button(
                "home-apply",
                if undo { "确认撤销" } else { "确认保存" },
                Tone::Primary,
                !trial,
            )
            .when(!trial, |el| {
                el.on_click(cx.listener(|this, _, _, cx| {
                    this.home.scroll.set_offset(point(px(0.), px(0.)));
                    if let Err(e) = this.confirm_home(cx) {
                        this.home.notice = Some(e)
                    }
                    cx.notify();
                }))
            }),
        );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .rounded(px(14.))
            .bg(rgb(theme::ROW))
            .border_1()
            .border_color(rgb(theme::ACCENT_LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(pill(
                        if undo {
                            "撤销上次更改"
                        } else {
                            "等待确认"
                        },
                        theme::RECORD,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(preview.title.clone()),
                    )
                    .when(gestures, |el| el.child(self.practice_button(cx))),
            )
            .when(gestures, |el| el.children(self.practice_view(&matches, cx)))
            .child(rows)
            .children(self.direct_wheel_review(preview, cx))
            .when(self.listener() != Listener::Listening, |el| {
                el.child(detail_line(
                    "当前没有监听键鼠。可以保存方案，恢复监听后生效。",
                    theme::RECORD,
                ))
            })
            .child(detail_line(
                if trial {
                    "现在去目标窗口按下组合，只显示匹配提示，命中一次或 15 秒后恢复。"
                } else if undo {
                    "只回退上次保存的操作配置，已经发生的外部操作不会撤回。"
                } else if disabling {
                    "确认保存后停止监听以上组合，仍可在触发器中重新启用。"
                } else if gestures {
                    "从圆点画到箭头。保存后按住对应鼠标键绘制，松开触发。"
                } else {
                    "请核对作用范围和动作。试按只验证组合，保存后启用项才会执行。"
                },
                theme::TEXT_MUTED,
            ))
            .child(controls)
    }

    fn home_author(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.home.job.is_some();
        let mut card = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(20.))
            .rounded(px(14.))
            .bg(rgb(theme::ROW))
            .border_1()
            .border_color(rgb(theme::BORDER_MID));
        if let Some((item, _)) = &self.home.edit {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(pill("修改", theme::ACCENT))
                    .child(div().flex_1().min_w_0().truncate().child(format!(
                        "{} · {}",
                        chord(item),
                        item.message
                    )))
                    .child(
                        button("home-stop-edit", "取消修改", Tone::Ghost, !busy).when(
                            !busy,
                            |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    this.home.edit = None;
                                    this.home.input.update(cx, |i, cx| i.set_text("", cx));
                                    cx.notify()
                                }))
                            },
                        ),
                    ),
            );
        } else {
            let mut heading = div().flex().items_center().gap(px(8.)).child(
                div()
                    .flex_1()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("描述触发方式和要做的事"),
            );
            if !busy && self.home.input.read(cx).text_ref().is_empty() {
                let (name, example) = if self.browser_connector_ui.installed() {
                    (
                        "示例 · 无痕打开当前页",
                        "仅在 Chrome 中按 CapsLock + I，用内置浏览器操作在无痕窗口打开当前网页，保留原标签页。",
                    )
                } else {
                    (
                        "示例 · 复制窗口标题",
                        "按 CapsLock + J，读取当前窗口标题，去掉末尾的应用名，再写入剪贴板。",
                    )
                };
                heading = heading.child(
                    small(button("home-prompt-example", name, Tone::Ghost, true)).on_click(
                        cx.listener(move |this, _, window, cx| {
                            if this.home.input.read(cx).text_ref().is_empty() {
                                this.home
                                    .input
                                    .update(cx, |input, cx| input.set_text(example, cx));
                                window.focus(&this.home.input.focus_handle(cx));
                                cx.notify();
                            }
                        }),
                    ),
                );
            }
            card = card.child(heading);
        }
        let has_packages = !self.action_service.catalog().actions.is_empty();
        let footer = div().flex().items_center().gap(px(8.)).child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED))
                .child(if busy {
                    "正在等待 Codex 返回方案…"
                } else if self.home.edit.is_some() {
                    "Codex CLI 将收到需求和这条操作的完整定义，可能产生用量。"
                } else {
                    "将需求交给本机 Codex CLI，可能产生用量。"
                }),
        );
        if busy {
            card.child(detail_line(
                self.home.input.read(cx).text(),
                theme::TEXT_SOFT,
            ))
            .child(footer.child(
                button("home-cancel", "取消生成", Tone::Secondary, true).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.home.job = None;
                        this.home.notice = Some("已取消，未生成方案。".into());
                        cx.notify()
                    },
                )),
            ))
        } else {
            card.child(self.home.input.clone())
                .when(has_packages, |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .child(
                                theme::switch("home-include-packages", self.home.include_packages)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.home.include_packages = !this.home.include_packages;
                                        cx.notify();
                                    })),
                            )
                            .child(detail_line(
                                "参考动作库 · 生成时提供可用动作的名称、标识和版本",
                                theme::TEXT_SOFT,
                            )),
                    )
                })
                .child(
                    footer
                        .child(
                            button("home-copy", "复制给 AI", Tone::Secondary, true)
                                .on_click(cx.listener(|this, _, _, cx| this.author_home(true, cx))),
                        )
                        .child(
                            icon_button(
                                "home-author",
                                Icon::Bolt,
                                "用 Codex 生成",
                                Tone::Primary,
                                true,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.author_home(false, cx))),
                        ),
                )
        }
    }

    pub(super) fn render_home(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let busy = self.home.job.is_some();
        let free = !busy
            && self.home.notice_review.is_none()
            && self.home.draft.is_none()
            && self.home.invalid.is_none()
            && self.home.wheel_batch.is_none();
        let compact = f32::from(window.viewport_size().width) < 950.;
        let practice = self.home_idle() && self.home.practice.is_some();
        let mut header = div().flex().items_center().gap(px(8.)).child(
            div()
                .flex_1()
                .text_size(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("我的操作"),
        );
        if self.home_idle() && (practice || self.triggers.bindings().iter().any(gestures::enabled))
        {
            header = header.child(self.practice_button(cx));
        }
        if self.home_idle() && !practice {
            header = header.child(
                small(button("home-paste", "粘贴方案", Tone::Secondary, true))
                    .on_click(cx.listener(|this, _, _, cx| this.paste_home(cx))),
            );
        }
        if free && !practice && self.home.has_undo {
            header = header.child(
                button("home-undo", "撤销上次更改", Tone::Ghost, true).on_click(cx.listener(
                    |this, _, _, cx| {
                        match reflex::pending(&settings::path(), true) {
                            Ok(draft) => {
                                this.home.practice = None;
                                this.home.draft = draft;
                                this.home.notice = None;
                                this.home.expanded = false
                            }
                            Err(e) => this.home.notice = Some(format!("无法撤销。{e}")),
                        }
                        cx.notify()
                    },
                )),
            );
        }
        header = header.child(
            icon_button("home-refresh", Icon::Refresh, "刷新", Tone::Ghost, true)
                .on_click(cx.listener(|this, _, _, cx| this.reload_home(cx))),
        );
        let mut body = div()
            .w_full()
            .max_w(px(980.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(px(if compact { 18. } else { 30. }))
            .child(header)
            .children(self.render_banner(cx));
        if let Some(message) = &self.home.notice {
            body = body.child(detail_line(message.clone(), theme::ACCENT));
        }
        if self.home_idle() && !practice {
            body = body.children(self.recent_gesture_entry(cx));
            body = body.children(self.undo_retirement_entry(cx));
            body = body.children(self.local_route_entries(cx));
        }
        if let Some(review) = &self.home.notice_review {
            body = body.child(self.notice_choices(review, cx));
        } else if let Some(batch) = &self.home.wheel_batch {
            body = body.child(match batch {
                direct::Review::Local(local) => self.local_review(local, cx),
                direct::Review::Chrome(choice) => self.chrome_review(choice, cx),
                direct::Review::Common(batch) => self.wheel_batch_review(batch, cx),
                direct::Review::History(choice) => self.history_review(choice, cx),
                direct::Review::Retire(choice) => self.retirement_review(choice, cx),
            });
        } else if let Some(e) = &self.home.invalid {
            body = body
                .child(detail_line(e.clone(), theme::DANGER))
                .child(div().flex().child(
                    button("home-clean", "丢弃失效方案", Tone::Secondary, true).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Err(e) = reflex::discard(&settings::path(), None) {
                                this.home.notice = Some(e);
                                cx.notify()
                            } else {
                                this.reload_home(cx)
                            }
                        }),
                    ),
                ));
        } else if let Some(preview) = &self.home.draft {
            body = body.child(self.home_review(preview, cx));
        } else if !practice {
            body = body
                .children(self.search_switch_entry(cx))
                .child(self.home_author(cx));
            if !busy && self.home.edit.is_none() {
                let mut samples = div().flex_none().flex().gap(px(10.));
                for (index, (name, detail, glyph)) in SAMPLES.iter().copied().enumerate() {
                    samples = samples.child(
                        div()
                            .id(("home-example", index))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .when(compact, |el| el.flex_col())
                            .gap(px(10.))
                            .items_center()
                            .p(px(12.))
                            .rounded(px(10.))
                            .bg(rgb(theme::ROW))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(rgb(theme::SURFACE_HI))
                                    .border_color(rgb(theme::ACCENT_LINE))
                            })
                            .child(icon_tile(
                                glyph,
                                [theme::ACCENT, theme::VIOLET, theme::ACCENT_2][index],
                                32.,
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                                    .child(detail_line(detail, theme::TEXT_MUTED)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.stage_home(sample(index), cx)
                            })),
                    );
                }
                body = body.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(detail_line("直接试用 · 无需 AI", theme::TEXT_MUTED))
                        .child(samples),
                );
            }
        }
        if !busy
            && !practice
            && self.home.notice_review.is_none()
            && self.home.edit.is_none()
            && self.home.invalid.is_none()
            && self.home.wheel_batch.is_none()
        {
            body = body.children(self.home_wheel_routes(cx));
        }
        if free {
            let matches = self.practice_matches();
            if practice {
                body = body.children(self.practice_view(&matches, cx));
            }
            let mut bindings: Vec<_> = self
                .triggers
                .bindings()
                .iter()
                .filter(|b| {
                    !practice || (gestures::enabled(b) && self.practice_includes(b.spec.id))
                })
                .collect();
            let scores: HashMap<_, _> = matches.iter().copied().collect();
            bindings.sort_by_key(|b| {
                let score = scores.get(&b.spec.id).copied().unwrap_or_default();
                std::cmp::Reverse((score, self.triggers.stats(b.spec.id).hits, b.spec.id))
            });
            let count = bindings.len();
            let mut rows = div().flex_none().flex().flex_col().child(
                div()
                    .flex()
                    .items_center()
                    .mb(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if practice && self.reviewing_gesture_miss() {
                                format!("当时参与匹配的手势 · {count}")
                            } else if practice {
                                format!("已启用的手势 · {count}")
                            } else {
                                format!("已保存的操作 · {count}")
                            }),
                    )
                    .children(self.notice_entry(cx))
                    .when(!practice, |row| {
                        row.child(
                            button("home-manual", "手动录制", Tone::Secondary, true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.open_page(Page::Triggers, cx);
                                    this.start_recording(cx)
                                }),
                            ),
                        )
                    })
                    .child(button("home-all", "管理全部", Tone::Ghost, true).on_click(
                        cx.listener(|this, _, _, cx| this.open_page(Page::Triggers, cx)),
                    )),
            );
            let limit = self.home.limit.max(matches.len());
            let stroke = self.replacement_stroke();
            let can_pick = practice && self.can_pick_practice();
            for item in bindings.into_iter().take(limit) {
                let id = item.spec.id;
                let (glyph, color) = action_look(&item.action);
                let description = if !item.enabled {
                    "已停用".to_owned()
                } else if let Some(e) = self.action_unavailable_reason(&item.action) {
                    e
                } else {
                    describe(item)
                };
                rows = rows.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .py(px(11.))
                        .border_t_1()
                        .border_color(rgb(theme::DIVIDER))
                        .child(icon(glyph, 18., color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(item.message.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child(description),
                                ),
                        )
                        .children(gestures::badge(&matches, id))
                        .child(
                            div()
                                .max_w(px(if compact { 132. } else { 265. }))
                                .overflow_hidden()
                                .child(gestures::trigger(item, if practice { 46. } else { 34. })),
                        )
                        .when(can_pick, |row| {
                            row.child(self.practice_target_button(item, cx))
                        })
                        .when_some(stroke, |row, drawn| {
                            row.child(self.stroke_button(item, drawn, cx))
                        })
                        .when(!practice, |row| {
                            row.child(
                                small(button(("home-open", id), "编辑", Tone::Ghost, true))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.select(id, cx)),
                                    ),
                            )
                            .child(
                                small(button(("home-edit", id), "用 AI 改", Tone::Secondary, true))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit_home(id, cx);
                                        window.focus(&this.home.input.focus_handle(cx));
                                    })),
                            )
                        }),
                );
            }
            if count > limit {
                rows = rows.child(button("home-more", "显示更多", Tone::Ghost, true).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.home.limit = limit + 24;
                        cx.notify()
                    }),
                ));
            }
            body = body.child(rows);
        }
        div().size_full().flex().flex_col().child(
            div()
                .id("reflex-home-scroll")
                .track_scroll(&self.home.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .items_center()
                .child(body),
        )
    }
}

fn detail_line(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(19.))
        .text_color(rgb(color))
        .child(text.into())
}

fn describe(item: &Binding) -> String {
    format!(
        "{} · {}{}",
        binding_context_label(item).unwrap_or_else(|| "所有应用".into()),
        action_detail(&item.action),
        if item.enabled { "" } else { " · 已停用" }
    )
}

fn chord(item: &Binding) -> String {
    reflex::labels(item).join(" + ")
}
