use crate::{
    appearance, caption, card,
    message_input::MessageInput,
    settings,
    sync_client::{self, Error, Link, Pairing, Review, SyncResult, SyncScope},
    theme::{self, Tone},
    Workspace,
};
use gpui::{div, prelude::*, px, Context, Div, Entity, FontWeight};
use omnitrigger_sync::{ConflictChoice, ALINKO_ENDPOINT};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const PAIR_FREQUENCY: Duration = Duration::from_secs(2);
const CALLBACK_FREQUENCY: Duration = Duration::from_millis(450);
const SYNC_FREQUENCY: Duration = Duration::from_secs(30);

fn next_login_check(desktop: bool) -> Instant {
    Instant::now()
        + if desktop {
            CALLBACK_FREQUENCY
        } else {
            PAIR_FREQUENCY
        }
}

pub(super) struct AccountSyncUi {
    endpoint: Entity<MessageInput>,
    custom: bool,
    link: Option<Link>,
    pairing: Option<Arc<Pairing>>,
    review: Option<Review>,
    status: Option<(String, bool)>,
    busy: bool,
    next: Instant,
    // 轮盘写入通知和云端对账共用一次磁盘快照，重试时间独立于网络轮询。
    reload: Option<Instant>,
    reload_error: Option<String>,
}

impl AccountSyncUi {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let (link, status) = match sync_client::current(&settings::path()) {
            Ok(link) => (link, None),
            Err(message) => (None, Some((message, true))),
        };
        let custom = link
            .as_ref()
            .is_some_and(|link| link.endpoint != ALINKO_ENDPOINT);
        let endpoint = cx.new(|cx| {
            let mut input = MessageInput::new(cx).with_character_limit(2048);
            input.set_placeholder("https://sync.example.com");
            if let Some(link) = link.as_ref().filter(|_| custom) {
                input.set_text(link.endpoint.clone(), cx);
            }
            input
        });
        Self {
            endpoint,
            custom,
            link,
            pairing: None,
            review: None,
            status,
            busy: false,
            next: Instant::now(),
            reload: None,
            reload_error: None,
        }
    }

    fn fail(&mut self, error: Error) {
        if matches!(error, Error::SignedOut) {
            self.link = None;
            self.review = None;
        }
        if matches!(error, Error::PairExpired) {
            self.pairing = None;
        }
        self.status = Some((error.message().into(), true));
    }
}

impl Workspace {
    pub(super) fn open_account_settings(&mut self, cx: &mut Context<Self>) {
        if self.account_sync.is_none() {
            return;
        }
        if self.has_configuration_draft(cx) {
            self.status = "已保留当前编辑。请先完成或取消编辑，再打开「账号与同步」。".into();
            cx.notify();
            return;
        }
        self.open_page(crate::Page::Settings, cx);
        self.settings_section = Some(crate::appearance_ui::SettingsSection::AccountSync);
    }

    fn account_task<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        task: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(state) = &mut self.account_sync else {
            return;
        };
        if state.busy {
            return;
        }
        state.busy = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move { task() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(state) = &mut this.account_sync {
                    state.busy = false;
                    done(this, result, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn connect_account(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.account_sync.as_ref() else {
            return;
        };
        let endpoint = if state.custom {
            state.endpoint.read(cx).text()
        } else {
            ALINKO_ENDPOINT.to_owned()
        };
        self.account_task(
            cx,
            move || {
                let pairing = sync_client::begin(&endpoint)?;
                let opened = omnitrigger_windows::open_target(pairing.url.as_str()).is_ok();
                Ok((pairing, opened))
            },
            |this, result, _| {
                let state = this.account_sync.as_mut().expect("account UI");
                match result {
                    Ok((pairing, opened)) => {
                        state.next = next_login_check(pairing.is_desktop());
                        state.pairing = Some(Arc::new(pairing));
                        state.status = (!opened).then(|| ("无法打开默认浏览器。".into(), true));
                    }
                    Err(error) => state.fail(error),
                }
            },
        );
    }

    fn open_account_login(&mut self, cx: &mut Context<Self>) {
        let Some(pairing) = self
            .account_sync
            .as_ref()
            .and_then(|state| state.pairing.clone())
        else {
            return;
        };
        self.account_task(
            cx,
            move || omnitrigger_windows::open_target(pairing.url.as_str()),
            |this, result, _| {
                let state = this.account_sync.as_mut().expect("account UI");
                state.status = result.err().map(|_| ("无法打开默认浏览器。".into(), true));
            },
        );
    }

    fn change_account_sync(&mut self, scope: SyncScope, enabled: bool, cx: &mut Context<Self>) {
        let Some(link) = self
            .account_sync
            .as_ref()
            .and_then(|state| state.link.clone())
        else {
            return;
        };
        self.account_task(
            cx,
            move || sync_client::set_collection(&settings::path(), &link, scope, enabled),
            |this, result, _| {
                let state = this.account_sync.as_mut().expect("account UI");
                match result {
                    Ok(link) => {
                        state.link = Some(link);
                        state.review = None;
                        state.status = None;
                        state.next = Instant::now();
                    }
                    Err(error) => state.fail(error),
                }
            },
        );
    }

    fn disconnect_account(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self
            .account_sync
            .as_ref()
            .and_then(|state| state.link.clone())
        else {
            return;
        };
        self.account_task(
            cx,
            move || sync_client::disconnect(&settings::path(), &link),
            |this, result, _| {
                let state = this.account_sync.as_mut().expect("account UI");
                match result {
                    Ok(revoked) => {
                        state.link = None;
                        state.review = None;
                        state.status = Some(if revoked {
                            ("已退出账号。".into(), false)
                        } else {
                            ("本机已退出。服务端暂不可达，会话将到期。".into(), true)
                        });
                    }
                    Err(error) => state.fail(error),
                }
            },
        );
    }

    fn has_configuration_draft(&self, cx: &gpui::App) -> bool {
        self.recording
            || self.pending.is_some()
            || self.preset_edit_id.is_some()
            || self.conflict.is_some()
            || self.confirm_delete.is_some()
            || self.home_changes_pending()
            || self.has_wheel_editor_draft(cx)
            || self.excluded_applications.has_edits(cx)
            || self
                .selected
                .and_then(|id| self.binding(id))
                .is_some_and(|binding| self.has_binding_edits(binding, cx))
    }

    fn can_apply_account_sync(&self, cx: &gpui::App) -> bool {
        !self.restarting
            && !self.legacy_close_requested
            && self.wheel_active.is_none()
            && self.drag_wheel_session.is_none()
            && self.gesture_choice.is_none()
            && self.link_review.is_none()
            && self.selection_run.is_none()
            && self.mouse_shortcut_invocations.is_empty()
            && self.local_invocations.is_empty()
            && self.search_invocations.is_empty()
            && !self.has_configuration_draft(cx)
            && !self
                .triggers
                .bindings()
                .iter()
                .map(|b| b.spec.id)
                .chain(self.wheel_runtime_ids.values().copied())
                .any(|id| self.action_running(id))
    }

    pub(super) fn poll_account_sync(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.account_sync.as_mut() else {
            return;
        };
        let now = Instant::now();
        if self
            .workspace_instance
            .as_ref()
            .is_some_and(|i| i.take_wheels_changed())
        {
            state.reload = Some(now);
        }
        if state.busy {
            return;
        }
        // 不能打断登录或清掉待核对的冲突。等待期间继续合并新的落盘通知。
        if let Some(due) = state.reload.filter(|_| state.pairing.is_none()) {
            if now < due || state.review.is_some() {
                return;
            }
            state.reload = Some(now + PAIR_FREQUENCY);
            if self.can_apply_account_sync(cx) {
                self.reload_account_configuration(cx);
            }
            return;
        }
        if now < state.next {
            return;
        }
        if let Some(pairing) = state.pairing.clone() {
            let desktop = pairing.is_desktop();
            self.account_task(
                cx,
                move || sync_client::finish(&settings::path(), &pairing),
                move |this, result, cx| {
                    let state = this.account_sync.as_mut().expect("account UI");
                    state.next = next_login_check(desktop);
                    match result {
                        Ok(Some(link)) => {
                            state.pairing = None;
                            state.custom = link.endpoint != ALINKO_ENDPOINT;
                            state.link = Some(link);
                            state.status = None;
                            state.next = Instant::now();
                        }
                        Ok(None) => {}
                        Err(error) => {
                            if desktop {
                                if let Some(pairing) = state.pairing.take() {
                                    cx.background_executor()
                                        .spawn(async move { pairing.cancel() })
                                        .detach();
                                }
                            }
                            state.fail(error);
                        }
                    }
                },
            );
        } else if state.link.as_ref().is_some_and(|link| link.enabled) && state.review.is_none() {
            state.next = now + PAIR_FREQUENCY;
            if self.can_apply_account_sync(cx) {
                self.sync_account(None, cx);
            }
        }
    }

    fn reload_account_configuration(&mut self, cx: &mut Context<Self>) {
        let result = self.reload_wheel_editor_snapshot(cx);
        let state = self.account_sync.as_mut().expect("account UI");
        match result {
            Ok(()) => {
                state.reload = None;
                state.reload_error = None;
            }
            Err(error) => {
                state.reload = Some(Instant::now() + PAIR_FREQUENCY);
                state.reload_error = Some(error);
            }
        }
        cx.notify();
    }

    fn sync_account(&mut self, choice: Option<ConflictChoice>, cx: &mut Context<Self>) {
        let Some(link) = self
            .account_sync
            .as_ref()
            .and_then(|state| state.link.clone())
        else {
            return;
        };
        if !link.enabled || !self.can_apply_account_sync(cx) {
            return;
        }
        let selected = choice.and_then(|choice| {
            self.account_sync
                .as_ref()?
                .review
                .clone()
                .map(|review| (review, choice))
        });
        self.account_task(
            cx,
            move || sync_client::sync(&settings::path(), &link, selected),
            |this, report, cx| {
                if report.changes.theme {
                    match appearance::load(&settings::path()) {
                        Ok(mode) => {
                            this.theme_mode = mode;
                            this.theme_error = None;
                            this.smooth_scroll.cancel_all();
                            cx.refresh_windows();
                        }
                        Err(error) => this.theme_error = Some(error),
                    }
                }
                let state = this.account_sync.as_mut().expect("account UI");
                if report.changes.configuration {
                    state.reload = Some(Instant::now());
                }
                match report.result {
                    Ok(SyncResult::Updated) => {
                        state.review = None;
                        state.status = Some(("同步完成。".into(), false));
                    }
                    Ok(SyncResult::Conflict(review)) => {
                        state.review = Some(review);
                        state.status = None;
                    }
                    Err(error) => state.fail(error),
                }
                state.next = Instant::now() + SYNC_FREQUENCY;
                if state.reload.is_some()
                    && state.review.is_none()
                    && this.can_apply_account_sync(cx)
                {
                    this.reload_account_configuration(cx);
                }
            },
        );
    }

    pub(super) fn render_account_sync(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.account_sync.as_ref()?;
        let available = !state.busy;
        let can_sync = available && self.can_apply_account_sync(cx);
        let body = card()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("账号与同步"),
            )
            .child(caption("同步颜色主题、全局触发器黑名单和基础触发器。"));
        let body = if let Some(link) = &state.link {
            let controls = div().flex().flex_wrap().gap(px(8.));
            let controls = if link.enabled {
                controls
                    .when(state.review.is_none(), |el| {
                        el.child(
                            theme::button("account-sync-now", "立即同步", Tone::Primary, can_sync)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.sync_account(None, cx)),
                                ),
                        )
                    })
                    .child(
                        theme::button("account-sync-pause", "暂停同步", Tone::Secondary, available)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_account_sync(SyncScope::Basic, false, cx)
                            })),
                    )
            } else {
                controls.child(
                    theme::button("account-sync-enable", "开启同步", Tone::Primary, available)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_account_sync(SyncScope::Basic, true, cx)
                        })),
                )
            };
            let provider = if link.endpoint == ALINKO_ENDPOINT {
                "Alinko"
            } else {
                &link.endpoint
            };
            body.child(
                div()
                    .text_size(px(13.))
                    .child(format!("{provider} · {}", link.account.name)),
            )
            .child(
                controls.child(
                    theme::button("account-logout", "退出账号", Tone::Ghost, available)
                        .on_click(cx.listener(|this, _, _, cx| this.disconnect_account(cx))),
                ),
            )
            .when(link.enabled, |el| {
                let enabled = link.gestures;
                el.child(
                    div().flex().items_center().flex_wrap().gap(px(10.))
                        .child(theme::button(
                            "account-sync-gestures",
                            if enabled { "关闭手势同步" } else { "开启手势同步" },
                            Tone::Secondary,
                            available,
                        ).on_click(cx.listener(move |this, _, _, cx| {
                            this.change_account_sync(SyncScope::Gestures, !enabled, cx)
                        })))
                        .child(caption(if enabled {
                            "已开启。关闭后保留本机和云端的手势。"
                        } else {
                            "此设备尚未同步手势。请在需要的设备上分别开启。"
                        })),
                )
                .child(caption("同步全局手势的轨迹、按键、说明和开关。支持复制、粘贴、退格、内置菜单、通知、面板和搜索。已启用的手势也会在其他已开启设备上生效。"))
            })
            .when(link.enabled, |el| {
                let enabled = link.wheels;
                el.child(
                    div().flex().items_center().flex_wrap().gap(px(10.))
                        .child(theme::button(
                            "account-sync-wheels",
                            if enabled { "关闭轮盘同步" } else { "开启轮盘同步" },
                            Tone::Secondary, available,
                        ).on_click(cx.listener(move |this, _, _, cx| {
                            this.change_account_sync(SyncScope::Wheels, !enabled, cx)
                        })))
                        .child(caption(if enabled {
                            "已开启。关闭后保留本机和云端的轮盘。"
                        } else {
                            "轮盘保存在本机。请在需要的设备上分别开启。"
                        })),
                )
                .child(caption("同步轮盘名称、应用进程名、布局、槽位标签与支持的动作。场景、程序、脚本和呼出绑定留在本机。"))
            })
            .when_some(state.review.as_ref(), |el, review| {
                el.child(caption(format!(
                    "本机与云端有 {} 处冲突。请选择冲突项采用哪一端的值。",
                    review.count(),
                )))
                .children(review.details().into_iter().map(caption))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            theme::button("sync-keep-local", "保留本机", Tone::Secondary, can_sync)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sync_account(Some(ConflictChoice::Local), cx)
                                })),
                        )
                        .child(
                            theme::button("sync-use-cloud", "使用云端", Tone::Secondary, can_sync)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sync_account(Some(ConflictChoice::Remote), cx)
                                })),
                        )
                        .child(
                            theme::button("sync-review", "重新检查", Tone::Ghost, can_sync)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.sync_account(None, cx)),
                                ),
                        ),
                )
            })
            .when(link.enabled && available && !can_sync, |el| {
                el.child(caption("完成当前录制或保存编辑后即可同步。"))
            })
        } else if let Some(pairing) = &state.pairing {
            let body = if pairing.is_desktop() {
                body.child(caption("请在本机浏览器中登录 Alinko，完成后将自动连接。"))
            } else {
                body.child(caption("请在浏览器中登录或注册，然后返回这里。"))
            };
            body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        theme::button(
                            "account-login-browser",
                            "重新打开浏览器",
                            Tone::Secondary,
                            available,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_account_login(cx))),
                    )
                    .child(
                        theme::button("account-cancel", "取消", Tone::Ghost, available).on_click(
                            cx.listener(|this, _, _, cx| {
                                let state = this.account_sync.as_mut().expect("account UI");
                                if !state.busy {
                                    if let Some(pairing) = state.pairing.take() {
                                        cx.background_executor()
                                            .spawn(async move { pairing.cancel() })
                                            .detach();
                                    }
                                    state.status = None;
                                    cx.notify();
                                }
                            }),
                        ),
                    ),
            )
        } else {
            body.when(state.custom, |el| el.child(caption("同步服务地址")))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .when(state.custom, |el| {
                            el.child(div().min_w(px(200.)).flex_1().child(state.endpoint.clone()))
                        })
                        .child(
                            theme::button(
                                "account-connect",
                                if state.custom {
                                    "连接账号"
                                } else {
                                    "登录 Alinko"
                                },
                                Tone::Primary,
                                available,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.connect_account(cx))),
                        )
                        .child(
                            theme::button(
                                "account-provider",
                                if state.custom {
                                    "返回 Alinko"
                                } else {
                                    "使用自建服务"
                                },
                                Tone::Ghost,
                                available,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let state = this.account_sync.as_mut().expect("account UI");
                                if !state.busy {
                                    state.custom = !state.custom;
                                    state.status = None;
                                    cx.notify();
                                }
                            })),
                        ),
                )
        };
        Some(
            body.when(state.busy && state.pairing.is_none(), |el| {
                el.child(caption("正在处理…"))
            })
            .when_some(state.status.as_ref(), |el, (text, failed)| {
                el.child(
                    caption(text.clone())
                        .when(*failed, |el| el.text_color(theme::rgb(theme::DANGER))),
                )
            })
            .when_some(state.reload_error.as_ref(), |el, error| {
                el.child(
                    caption(format!("配置暂未载入，将自动重试。{error}"))
                        .text_color(theme::rgb(theme::DANGER)),
                )
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{appearance_ui::SettingsSection, Page, StartupOptions};
    use omnitrigger_windows::WorkspaceInstance;

    #[test]
    #[ignore = "独立隐藏窗口，临时配置，不安装监听或登录账号"]
    fn isolated_account_navigation_and_deferred_wheel_reload() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let wheels = dir.path().join("wheels.json");
        settings::use_path(config.clone()).unwrap();
        let original = vec![settings::defaults().remove(0)];
        settings::save(&settings::defaults(), &original).unwrap();
        let save = move |label: &str| {
            let file = serde_json::json!({"version":8,"wheels":[{
                "id":"test","name":"临时轮盘","slots":[{"label":label,"action":{"kind":"edit_wheel"}}]
            }]});
            std::fs::write(&wheels, file.to_string()).unwrap();
        };
        save("原格");
        gpui::Application::new()
            .with_assets(crate::Assets)
            .run(move |cx| {
                crate::message_input::init(cx);
                let options = gpui::WindowOptions {
                    show: false,
                    focus: false,
                    ..Default::default()
                };
                let handle = cx
                    .open_window(options, |window, cx| {
                        let handle = gpui::Window::window_handle(&*window);
                        cx.new(|cx| {
                            Workspace::new(
                                cx,
                                StartupOptions {
                                    mouse_shortcuts: None,
                                    wheel_input_policy:
                                        omnitrigger_core::WheelInputPolicy::Unfiltered,
                                    ui_smoke: false,
                                    browser_connector_settings: false,
                                    appearance_settings: false,
                                    text_history_page: false,
                                    text_history_target: None,
                                    text_history_ui_window: None,
                                    panel: false,
                                    wheel: None,
                                    overlay_launch_target: None,
                                    wheel_editor: true,
                                    listen: false,
                                    test_profile: Some("本机轮盘核对".into()),
                                    test_data: true,
                                },
                                handle,
                                Err("使用系统标题栏".into()),
                            )
                        })
                    })
                    .unwrap();
                handle
                    .update(cx, |v, _, cx| {
                        // 测试档平时不初始化账号 UI；临时目录没有会话，也不查询系统登录启动项。
                        v.account_sync = Some(AccountSyncUi::new(cx));
                        let key = format!("web-wheel-{}", std::process::id());
                        v.workspace_instance = WorkspaceInstance::open_in_tray(&key).unwrap();
                        v.select_wheel_cell((0, 0), cx);
                        v.wheel_slot_label
                            .update(cx, |input, cx| input.set_text("草稿", cx));
                        v.open_account_settings(cx);
                        assert_eq!(v.page, Page::Wheels);
                        // 网页轮盘和本机开关共用一个通知。两份配置应同时生效。
                        let mut disabled = original.clone();
                        disabled[0].enabled = false;
                        settings::save(&original, &disabled).unwrap();
                        save("网页保存");
                        assert!(WorkspaceInstance::notify_wheels_changed(&key).unwrap());
                        v.poll_account_sync(cx);
                        assert_eq!(v.wheel_slot_label.read(cx).text_ref(), "草稿");
                        assert_eq!(v.wheels.wheels[0].slots[0].label, "原格");
                        assert_eq!(v.triggers.bindings(), original);
                        assert!(matches!(
                            v.triggers.toggle(original[0].spec.id),
                            Err(crate::service::TriggerError::ReloadRequired(_))
                        ));
                        v.wheel_slot_label
                            .update(cx, |input, cx| input.set_text("原格", cx));
                        let retry = |v: &mut Workspace, cx: &mut Context<Workspace>| {
                            let due = v.account_sync.as_mut().unwrap().reload.as_mut().unwrap();
                            *due = Instant::now();
                            v.poll_account_sync(cx);
                        };
                        v.account_sync.as_mut().unwrap().busy = true;
                        retry(v, cx);
                        v.account_sync.as_mut().unwrap().busy = false;
                        v.message
                            .update(cx, |input, cx| input.set_text("未提交的说明", cx));
                        retry(v, cx);
                        assert_eq!(v.message.read(cx).text_ref(), "未提交的说明");
                        v.load_selected_message(cx);
                        v.pending = Some(settings::defaults().remove(1).spec);
                        retry(v, cx);
                        assert!(v.pending.take().is_some());
                        v.conflict = Some(settings::Conflict {
                            title: "按键冲突",
                            detail: String::new(),
                            other: v.selected,
                        });
                        retry(v, cx);
                        assert!(v.conflict.take().is_some());
                        v.local_invocations.insert(1, 1);
                        retry(v, cx);
                        v.local_invocations.clear();
                        assert_eq!(v.wheels.wheels[0].slots[0].label, "原格");
                        let lock = settings::lock_config(&config, "热键").unwrap();
                        retry(v, cx);
                        assert!(v.account_sync.as_ref().unwrap().reload_error.is_some());
                        assert_eq!(v.triggers.bindings(), original);
                        drop(lock);
                        retry(v, cx);
                        assert!(v.account_sync.as_ref().unwrap().reload.is_none());
                        assert_eq!(v.page, Page::Wheels);
                        assert_eq!(v.wheel_cell, Some((0, 0)));
                        assert_eq!(v.wheel_slot_label.read(cx).text_ref(), "网页保存");
                        assert_eq!(v.triggers.bindings(), disabled);
                        assert!(v.triggers.active_specs(|_| true).0.is_empty());
                        // 仅修改触发器也要重新下发可监听的组合，轮盘仍保留选中位置。
                        settings::save(&disabled, &original).unwrap();
                        assert!(WorkspaceInstance::notify_wheels_changed(&key).unwrap());
                        v.poll_account_sync(cx);
                        assert_eq!(
                            v.triggers.active_specs(|_| true).0,
                            std::slice::from_ref(&original[0].spec)
                        );
                        assert_eq!(v.wheel_cell, Some((0, 0)));
                        assert_eq!(v.wheel_slot_label.read(cx).text_ref(), "网页保存");
                        // 只有名单变更时，网页通知也要刷新主窗口和当前生效的排除范围。
                        let names =
                            omnitrigger_core::ExcludedApplications::new(vec!["Chrome.exe".into()])
                                .unwrap();
                        settings::save_excluded_applications(
                            &config,
                            v.excluded_applications.saved(),
                            &names,
                        )
                        .unwrap();
                        assert!(WorkspaceInstance::notify_wheels_changed(&key).unwrap());
                        v.poll_account_sync(cx);
                        assert_eq!(v.excluded_applications.names(), ["chrome"]);
                        assert_eq!(v.excluded_applications.saved(), &names);
                        assert_eq!(v.wheel_cell, Some((0, 0)));
                        v.open_account_settings(cx);
                        assert_eq!(v.page, Page::Settings);
                        assert_eq!(v.settings_section, Some(SettingsSection::AccountSync));
                        for gestures in [false, true] {
                            v.account_sync.as_mut().unwrap().link = Some(Link {
                                endpoint: ALINKO_ENDPOINT.into(),
                                account: omnitrigger_sync::Account {
                                    id: uuid::Uuid::new_v4(),
                                    name: "本机界面检查".into(),
                                },
                                enabled: true,
                                gestures,
                                wheels: !gestures,
                            });
                            assert!(v.render_account_sync(cx).is_some());
                        }
                        v.account_sync.as_mut().unwrap().link = None;
                    })
                    .unwrap();
                cx.quit();
            });
    }
}
