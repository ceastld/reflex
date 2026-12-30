use super::{Operation, Prepared, Verb, ID};
use crate::{
    action_library::extension_card, button, caption, desktop_host, plugin_install,
    plugins::PluginActionRef, script_ui, settings, small, theme, ActionSpec, Icon, Tone, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

mod recording;

fn history_button(test_data: bool) -> Verb {
    if test_data {
        Verb::ClipToggle
    } else {
        Verb::ClipShow
    }
}

impl Verb {
    pub(crate) fn workspace_button(self, test_data: bool) -> Option<&'static str> {
        if test_data && !matches!(self, Self::ClipToggle | Self::SearchToggle) {
            return None;
        }
        match self {
            Self::FileMenu => Some("打开文件菜单"),
            Self::ClipboardMenu | Self::WindowMenu | Self::TextMenu => Some("打开菜单"),
            Self::SearchClipboard => Some("搜索剪贴板"),
            Self::ClipShow => Some("打开历史"),
            _ if self.needs_target() => None,
            _ => Some("运行"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setup {
    Enable,
    Repair,
    Preparing,
}

// 判断宿主自身的状态。网页收藏缺少浏览器连接器时，不能提示用户修复 EaClip。
fn setup(
    test_data: bool,
    enabled: bool,
    installed: Option<&semver::Version>,
    changing: bool,
) -> Option<Setup> {
    if test_data {
        None
    } else if changing {
        Some(Setup::Preparing)
    } else if !enabled {
        Some(Setup::Enable)
    } else if installed.is_none() {
        Some(Setup::Repair)
    } else {
        None
    }
}

impl Workspace {
    pub(crate) fn eaclip_verb(&self, reference: &PluginActionRef) -> Result<Verb, String> {
        if let Some(error) = &self.plugin_settings_error {
            return Err(error.clone());
        }
        if self.eaclip_changing {
            return Err("正在准备 EaClip，请稍候。".into());
        }
        let verb = self
            .plugins
            .eaclip_verb(reference, self.test_data)
            .map_err(|e| e.to_string())?;
        if verb.needs_page_connector() && !self.browser_connector_ui.installed() {
            return Err("网页收藏需要浏览器连接器，请先在扩展页安装。".into());
        }
        Ok(verb)
    }

    pub(crate) fn dispatch_eaclip(
        &mut self,
        id: u64,
        reference: &PluginActionRef,
        target: Option<omnitrigger_windows::ShortcutTarget>,
        source: crate::HitSource,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let mut receipt = None;
        let result = self.eaclip_verb(reference).and_then(|verb| {
            if self.test_data {
                match verb {
                    Verb::ClipToggle => {
                        let snapshot = target.and_then(|target| {
                            desktop_host::DesktopHost::capture(Some(target)).choice_target()
                        });
                        script_ui::toggle_workspace_history(id, snapshot, cx);
                    }
                    Verb::SearchToggle => self.open_test_history_search(id, cx),
                    _ => return Err("测试档不连接日常 EaClip。".into()),
                }
                return Ok(());
            }
            let (invocation, review) = self.executor.submit_eaclip(id, verb, target, source)?;
            if let Some(session) = review {
                self.link_review = Some((invocation, source, session));
            } else {
                receipt = Some(invocation);
                self.direct_feedback
                    .host_accepted(id, invocation, verb, source);
            }
            self.action_error = None;
            self.record_action_status(id, format!("正在请求 EaClip · {}…", verb.wheel_label()));
            Ok(())
        });
        if let Err(mut error) = result {
            if !self.test_data {
                if let Some(notice) = crate::direct_feedback::host_rejection(reference, source) {
                    error = notice.hint.into();
                    self.direct_notice(notice, cx);
                } else if source == crate::HitSource::Search && Verb::is_local_shortcut(reference) {
                    error = "未提交，请检查原窗口和 EaClip 状态。".into();
                }
            }
            self.action_error = Some((id, error.clone()));
            self.record_action_status(id, error);
        }
        cx.notify();
        receipt
    }

    pub(crate) fn can_run_eaclip(&self) -> bool {
        !self.recording
            && !self.legacy_close_requested
            && !self.eaclip_busy
            && !self.eaclip_changing
            && self.plugin_settings_error.is_none()
            && !self.executor.is_plugin_running(ID)
    }

    fn workspace_target(
        &self,
        window: &Window,
    ) -> Result<omnitrigger_windows::ShortcutTarget, String> {
        let changed = crate::selection_actions::MENU_TARGET_CHANGED;
        if gpui::Window::window_handle(window) != self.main_window {
            return Err(changed.into());
        }
        let Ok(RawWindowHandle::Win32(handle)) =
            HasWindowHandle::window_handle(window).map(|h| h.as_raw())
        else {
            return Err(changed.into());
        };
        omnitrigger_windows::capture_matching_shortcut_target(handle.hwnd.get())
            .map_err(|_| changed.to_owned())
    }

    pub(crate) fn run_eaclip(
        &mut self,
        reference: PluginActionRef,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_run_eaclip() {
            return;
        }
        let Some(verb) = Verb::from_reference(&reference) else {
            return;
        };
        if verb.workspace_button(self.test_data).is_none() {
            return;
        }
        let Some(id) = self.draft_id(None) else {
            return;
        };
        if self.test_data || !(verb.is_window_entry() || verb == Verb::FileMenu) {
            self.dispatch_action(id, ActionSpec::Plugin(reference), cx);
            return;
        }
        // 只认点击的主窗口。快捷键、面板、快搜和轮盘仍按原来的来源核对目标。
        let result = self.eaclip_verb(&reference).and_then(|verb| {
            let target = self.workspace_target(window)?;
            if verb == Verb::FileMenu {
                self.executor.submit_workspace_file_menu(id, target)?;
                self.action_error = None;
                self.record_action_status(id, "正在请求 EaClip · 文件菜单…".into());
            } else {
                self.dispatch_action_context(
                    id,
                    ActionSpec::Plugin(reference.clone()),
                    Some(target),
                    None,
                    crate::HitSource::Preview,
                    cx,
                );
            }
            Ok(())
        });
        if let Err(error) = result {
            self.action_error = Some((id, error.clone()));
            self.record_action_status(id, error);
        }
        cx.notify();
    }

    fn save_eaclip(
        &mut self,
        enabled: bool,
        version: Option<&semver::Version>,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .plugins
            .set_eaclip_enabled(&settings::path(), enabled, version)
            .map_err(|e| e.to_string());
        self.eaclip_update = None;
        self.eaclip_status = result.as_ref().err().cloned();
        self.apply_plugin_settings(result, "EaClip", enabled, cx);
    }

    fn can_prepare_eaclip(&self) -> bool {
        !self.recording
            && !self.eaclip_busy
            && self.install_events.is_none()
            && self.plugin_settings_error.is_none()
            && !self.executor.is_plugin_running(ID)
            && !self.legacy_close_requested
    }

    fn start_eaclip(&mut self, op: Operation, cx: &mut Context<Self>) {
        if !self.can_prepare_eaclip() {
            return;
        }
        if self.test_data {
            if matches!(op, Operation::Enable) {
                self.save_eaclip(true, None, cx);
            }
            return;
        }
        let changing = !matches!(op, Operation::Check);
        self.error = None;
        match plugin_install::start_eaclip(op) {
            Ok(events) => {
                self.install_events = Some(events);
                self.eaclip_busy = true;
                self.eaclip_changing = changing;
                self.eaclip_status = Some(
                    if changing {
                        "正在核对本机 EaClip…"
                    } else {
                        "正在检查更新…"
                    }
                    .into(),
                );
                if changing {
                    self.sync_bindings();
                    self.refresh_panel(cx);
                }
            }
            Err(error) => self.eaclip_status = Some(error),
        }
        cx.notify();
    }

    fn eaclip_setup(&self) -> Option<Setup> {
        setup(
            self.test_data,
            self.plugins.eaclip_enabled(),
            self.plugins.eaclip_version(),
            self.eaclip_changing,
        )
    }

    fn enable_wheel_test_history(&mut self, cx: &mut Context<Self>) {
        // 即使旧按钮的事件延迟到达，也不能转入日常安装流程。
        if self.test_data && !self.plugins.eaclip_enabled() {
            self.start_eaclip(Operation::Enable, cx);
        }
    }

    pub(crate) fn wheel_eaclip_setup(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.test_data {
            return self.inline_eaclip_setup(cx);
        }
        if self.plugins.eaclip_enabled() {
            return None;
        }
        if let Some(error) = &self.plugin_settings_error {
            return Some(caption(error.clone()).text_color(theme::rgb(theme::DANGER_TEXT)));
        }
        let active = self.can_prepare_eaclip();
        let enable = small(button(
            "wheel-enable-test-history",
            "在本档启用",
            Tone::Primary,
            active,
        ))
        .when(active, |el| {
            el.on_click(cx.listener(|this, _, _, cx| this.enable_wheel_test_history(cx)))
        });
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(enable.flex_none())
                .child(caption("仅使用本档文本历史和筛选。").min_w_0().flex_1()),
        )
    }

    /// 仅准备依赖。完成后保留原格子或动作筛选，等待用户明确选择动作。
    pub(crate) fn inline_eaclip_setup(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.eaclip_setup()?;
        if let Some(error) = &self.plugin_settings_error {
            return Some(caption(error.clone()).text_color(theme::rgb(theme::DANGER_TEXT)));
        }
        let (label, hint) = match state {
            Setup::Enable => ("启用 EaClip", "连接或启动本机 EaClip，缺少时自动安装。"),
            Setup::Repair => ("修复 EaClip", "重新校验并连接 EaClip，必要时安装并重启。"),
            Setup::Preparing => {
                return Some(caption(
                    self.eaclip_status
                        .clone()
                        .unwrap_or_else(|| "正在准备 EaClip…".into()),
                ));
            }
        };
        let failure = self.eaclip_status.clone().or_else(|| {
            if state == Setup::Repair {
                self.eaclip_verb(&PluginActionRef::eaclip(Verb::ClipToggle))
                    .err()
            } else {
                None
            }
        });
        let active = self.can_prepare_eaclip();
        let prepare =
            small(button("eaclip-inline-setup", label, Tone::Primary, active)).when(active, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    if this.eaclip_setup() == Some(state) {
                        this.start_eaclip(Operation::Enable, cx);
                    }
                }))
            });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(prepare.flex_none())
                        .child(caption(hint).min_w_0().flex_1()),
                )
                .when_some(failure, |el, error| {
                    el.child(caption(error).text_color(theme::rgb(theme::DANGER_TEXT)))
                }),
        )
    }

    pub(crate) fn finish_eaclip(
        &mut self,
        result: Result<Prepared, String>,
        cx: &mut Context<Self>,
    ) {
        let changing = std::mem::take(&mut self.eaclip_changing);
        // 安装修复可能已经落盘但连接未成功。这时不能只凭文件存在就隐藏失败与重试入口。
        let retry_setup = changing && result.is_err() && self.eaclip_setup().is_some();
        match result {
            Ok(Prepared::Ready(version)) => self.save_eaclip(true, Some(&version), cx),
            Ok(Prepared::Checked { current, latest }) => {
                self.eaclip_update = (latest > current).then_some(latest);
                self.eaclip_status = Some(match &self.eaclip_update {
                    Some(v) => format!("可更新至 {v}。更新时会正常退出并重新启动 EaClip。"),
                    None => format!("已是最新版本 {current}。"),
                });
            }
            Err(error) => self.eaclip_status = Some(error),
        }
        if changing {
            if !retry_setup {
                self.plugins.refresh_availability();
            }
            self.sync_bindings();
            self.refresh_panel(cx);
        }
        cx.notify();
    }

    fn draft_eaclip_shortcut(&mut self, verb: Verb, cx: &mut Context<Self>) {
        use omnitrigger_core::{Activation, Button, KeyboardMatching};

        let reference = PluginActionRef::eaclip(verb);
        if self.test_data
            || self.recording
            || self.eaclip_busy
            || self.eaclip_verb(&reference).is_err()
        {
            return;
        }
        if self.pending.is_some()
            || self
                .selected
                .and_then(|id| self.binding(id))
                .is_some_and(|binding| self.has_binding_edits(binding, cx))
        {
            self.eaclip_status = Some("请先在触发器页保存或取消正在编辑的操作。".into());
            cx.notify();
            return;
        }
        // 两个按键都明确写在按钮上。只准备新草稿，不改动作库默认键或已有绑定。
        let (title, held, key, matching) = match verb {
            Verb::ClipToggle => (
                "切换剪贴板历史",
                vec![Button::Key(17), Button::Key(16)],
                81,
                KeyboardMatching::ObservedModifiers,
            ),
            Verb::FileMenu => (
                "文件菜单",
                vec![Button::Key(20)],
                77,
                KeyboardMatching::Exact,
            ),
            _ => return,
        };
        let Some(id) = self.draft_id(None) else {
            cx.notify();
            return;
        };
        let spec = omnitrigger_core::TriggerSpec {
            id,
            held,
            activation: Activation::Press(Button::Key(key)),
            keyboard: omnitrigger_core::KeyboardPolicy {
                matching,
                ..Default::default()
            },
            conditions: vec![],
            process_scope: Default::default(),
            pointer_scope: Default::default(),
            wheel: Default::default(),
        };
        self.open_plugin_draft(reference, title, spec, cx);
        self.eaclip_status = None;
        self.status = format!("已填入 EaClip「{title}」快捷键，检查后保存才会生效。");
        cx.notify();
    }

    pub(crate) fn eaclip_card(&self, cx: &mut Context<Self>) -> Div {
        let enabled = self.plugins.eaclip_enabled();
        let ready = enabled && (self.test_data || self.plugins.eaclip_version().is_some());
        let active = !self.recording
            && self.plugin_settings_error.is_none()
            && !self.executor.is_plugin_running(ID);
        let editable = self.can_prepare_eaclip();
        let update = self.eaclip_update.clone();
        let description = if self.test_data {
            "测试档只使用本档文本历史与筛选功能，不安装或连接日常 EaClip。".into()
        } else if let Some(version) = self.plugins.eaclip_version() {
            format!("已启用 {version} · 从这里打开文件菜单不带选区。")
        } else if enabled {
            "运行文件缺失或不完整。修复将保留绑定，必要时重启 EaClip。".into()
        } else {
            "自动接入或安装并启动 EaClip。剪贴板采集和开机启动沿用 EaClip 设置。".into()
        };
        let label = if self.eaclip_busy {
            "正在处理…"
        } else if !enabled {
            "启用"
        } else if !ready {
            "修复"
        } else {
            "打开历史"
        };
        let history = history_button(self.test_data);
        extension_card(
            Icon::Clipboard,
            theme::ACCENT,
            "EaClip 剪贴板与收藏",
            description,
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when(ready && !self.test_data, |row| {
                    row.child(
                        button(
                            "eaclip-open-file-menu",
                            "打开文件菜单",
                            Tone::Secondary,
                            self.can_run_eaclip(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run_eaclip(PluginActionRef::eaclip(Verb::FileMenu), window, cx);
                        })),
                    )
                })
                .child(
                    button(
                        "eaclip-main",
                        label,
                        Tone::Primary,
                        if ready {
                            self.can_run_eaclip()
                        } else {
                            editable
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if ready {
                            this.run_eaclip(PluginActionRef::eaclip(history), window, cx);
                        } else {
                            this.start_eaclip(Operation::Enable, cx);
                        }
                    })),
                ),
        )
        .when_some(self.eaclip_status.clone(), |el, message| {
            el.child(caption(message))
        })
        .when(enabled, |el| {
            el.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .when(ready, |el| {
                        el.child(
                            small(button(
                                "eaclip-bind-history",
                                "绑定历史",
                                Tone::Ghost,
                                active,
                            ))
                            .on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.choose_plugin_action(
                                        PluginActionRef::eaclip(Verb::ClipToggle),
                                        "切换剪贴板历史".into(),
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            small(button(
                                "eaclip-bind-search",
                                "绑定搜索",
                                Tone::Ghost,
                                active,
                            ))
                            .on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.choose_plugin_action(
                                        PluginActionRef::eaclip(Verb::SearchToggle),
                                        "切换聚合搜索".into(),
                                        cx,
                                    )
                                },
                            )),
                        )
                    })
                    .when(ready && !self.test_data, |el| {
                        el.children(
                            [
                                (
                                    "eaclip-history-chord",
                                    "绑定历史 Ctrl+Shift+Q",
                                    Verb::ClipToggle,
                                ),
                                (
                                    "eaclip-bind-file-menu",
                                    "绑定菜单 CapsLock+M",
                                    Verb::FileMenu,
                                ),
                            ]
                            .into_iter()
                            .map(|(id, label, verb)| {
                                small(button(id, label, Tone::Ghost, active && !self.eaclip_busy))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.draft_eaclip_shortcut(verb, cx)
                                    }))
                            }),
                        )
                        .child(
                            small(button(
                                "eaclip-check",
                                if update.is_some() {
                                    "更新并重启"
                                } else {
                                    "检查更新"
                                },
                                Tone::Ghost,
                                editable,
                            ))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if this.eaclip_update == update {
                                        this.start_eaclip(
                                            update
                                                .clone()
                                                .map_or(Operation::Check, Operation::Update),
                                            cx,
                                        )
                                    }
                                },
                            )),
                        )
                    })
                    .child(
                        small(button("eaclip-disable", "停用", Tone::Ghost, editable)).on_click(
                            cx.listener(|this, _, _, cx| this.save_eaclip(false, None, cx)),
                        ),
                    ),
            )
        })
        .when(!self.test_data, |card| {
            card.child(self.wheel_policy_control(cx))
        })
    }
}

#[cfg(test)]
#[test]
fn workspace_buttons_open_history_and_a_plain_menu_without_exposing_selection_actions() {
    assert_eq!(history_button(false), Verb::ClipShow);
    assert_eq!(history_button(true), Verb::ClipToggle);
    assert_eq!(
        history_button(false).request(0, None).unwrap()["line"],
        "clip show --tab clip"
    );
    assert_eq!(Verb::FileMenu.workspace_button(false), Some("打开文件菜单"));
    assert_eq!(Verb::ClipShow.workspace_button(false), Some("打开历史"));
    for verb in super::WHEEL_VERBS {
        assert_eq!(verb.workspace_button(true), None);
        if verb.is_category_menu() {
            assert_eq!(verb.workspace_button(false), Some("打开菜单"));
        } else if verb == Verb::SearchClipboard {
            assert_eq!(verb.workspace_button(false), Some("搜索剪贴板"));
        } else if verb.needs_target() && verb != Verb::FileMenu {
            assert_eq!(verb.workspace_button(false), None);
        }
    }
    for verb in super::HISTORY_VERBS {
        assert_eq!(verb.workspace_button(true), Some("运行"));
        assert_eq!(verb.workspace_button(false), Some("运行"));
    }
}

#[cfg(test)]
#[test]
fn clipboard_rechecks_foreground_without_reading_selection() {
    use super::InvocationSource;
    for verb in [Verb::ClipToggle, Verb::ClipShow] {
        assert!(!verb.needs_target());
        for source in [
            InvocationSource::QuickSearch,
            InvocationSource::PanelButton,
            InvocationSource::Action,
        ] {
            let mut checks = [Ok(()), Err("私有窗口信息".to_owned())].into_iter();
            let mut guard = || source.check_target(verb, || checks.next().unwrap());
            guard().unwrap();
            let error = guard().unwrap_err();
            let expected = if source == InvocationSource::PanelButton {
                crate::panel_direct::TARGET_CHANGED
            } else {
                crate::selection_actions::MENU_TARGET_CHANGED
            };
            assert_eq!(error, expected);
        }
    }
    InvocationSource::Action
        .check_target(Verb::SearchToggle, || panic!("不扩大其他动词的限制"))
        .unwrap();
}

#[cfg(test)]
#[test]
fn inline_setup_distinguishes_missing_disabled_and_ready_hosts() {
    let version = semver::Version::new(1, 0, 0);
    assert_eq!(setup(false, false, None, false), Some(Setup::Enable));
    assert_eq!(setup(false, true, None, false), Some(Setup::Repair));
    assert_eq!(setup(false, false, None, true), Some(Setup::Preparing));
    assert_eq!(
        setup(false, true, Some(&version), true),
        Some(Setup::Preparing)
    );
    assert_eq!(setup(false, true, Some(&version), false), None);
    for enabled in [false, true] {
        assert_eq!(setup(true, enabled, None, false), None);
        assert_eq!(setup(true, enabled, Some(&version), true), None);
    }
}

#[cfg(test)]
#[test]
#[ignore = "独立进程创建隐藏 GPUI 测试窗口，不安装 Hook 或连接日常宿主"]
fn isolated_extension_ui() {
    use gpui::{Application, WindowOptions};
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("bindings.json");
    settings::use_path(config.clone()).unwrap();
    let recording_path = config.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let window = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |window, cx| {
                        let handle = gpui::Window::window_handle(&*window);
                        cx.new(|cx| {
                            let mut view = Workspace::new(
                                cx,
                                crate::StartupOptions {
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
                                    wheel_editor: false,
                                    listen: false,
                                    test_profile: Some("EaClip 验证".into()),
                                    test_data: true,
                                },
                                handle,
                                Err("使用系统标题栏".into()),
                            );
                            view.page = crate::Page::Extensions;
                            view
                        })
                    },
                )
                .unwrap();
            window
                .update(cx, |v, w, cx| {
                    let action = PluginActionRef::eaclip(Verb::SearchToggle);
                    assert!(!v.plugins.eaclip_enabled());
                    assert!(v.inline_browser_setup(cx).is_none());
                    assert!(v.inline_eaclip_setup(cx).is_none());
                    assert!(v.wheel_eaclip_setup(cx).is_some());
                    v.eaclip_busy = true;
                    v.enable_wheel_test_history(cx);
                    assert!(!v.plugins.eaclip_enabled());
                    v.eaclip_busy = false;
                    v.plugin_settings_error = Some("设置不可用".into());
                    v.enable_wheel_test_history(cx);
                    assert!(!v.plugins.eaclip_enabled());
                    v.plugin_settings_error = None;
                    v.action_search
                        .update(cx, |input, cx| input.set_text("搜索收藏", cx));
                    v.select_wheel(v.wheels.wheels[0].id.clone(), cx);
                    v.select_wheel_cell((2, 0), cx);
                    v.enable_wheel_test_history(cx);
                    assert!(v.plugins.eaclip_enabled());
                    assert!(v.install_events.is_none());
                    assert!(v.inline_eaclip_setup(cx).is_none());
                    assert!(v.wheel_eaclip_setup(cx).is_none());
                    assert_eq!(v.wheel_cell, Some((2, 0)));
                    for (sector, verb) in [(0, Verb::ClipToggle), (1, Verb::SearchToggle)] {
                        if sector != 0 {
                            v.select_wheel_cell((2, sector), cx);
                        }
                        assert!(v.wheel_slot_selected.is_none());
                        v.put_wheel_eaclip(verb, cx);
                        let saved = crate::wheels::Wheels::load(&settings::path()).unwrap();
                        let wheel = &saved.wheels[0];
                        let index = crate::wheel_workspace::slot_at(wheel, 2, sector).unwrap();
                        let slot = &wheel.slots[index];
                        assert_eq!(slot.label, verb.wheel_label());
                        assert_eq!(
                            slot.action,
                            ActionSpec::Plugin(PluginActionRef::eaclip(verb))
                        );
                        assert!(!v.executor.is_plugin_running(ID));
                        assert!(v.install_events.is_none());
                    }
                    drop(v.render_extensions(cx));
                    drop(v.render_actions(w, cx));
                    assert_eq!(v.action_search.read(cx).text(), "搜索收藏");
                    for verb in super::WHEEL_VERBS {
                        let reference = PluginActionRef::eaclip(verb);
                        assert!(v.eaclip_verb(&reference).is_err());
                        assert!(v
                            .dispatch_eaclip(700, &reference, None, crate::HitSource::Preview, cx)
                            .is_none());
                        assert!(!v.executor.is_plugin_running(ID));
                    }
                    assert!(v
                        .dispatch_eaclip(
                            701,
                            &PluginActionRef::eaclip(Verb::FileMenu),
                            None,
                            crate::HitSource::Search,
                            cx,
                        )
                        .is_none());
                    assert!(v.action_error.as_ref().is_some_and(|(id, _)| *id == 701));
                    assert!(!v.executor.is_plugin_running(ID));
                    v.run_eaclip(action.clone(), w, cx);
                    assert!(v.page == crate::Page::TextHistory);
                    assert!(!v.executor.is_plugin_running(ID));
                    v.choose_plugin_action(action.clone(), "切换聚合搜索".to_string(), cx);
                    assert_eq!(v.draft_action, ActionSpec::Plugin(action.clone()));
                    assert!(v.pending.is_some());
                    v.save_eaclip(false, None, cx);
                    assert!(v.eaclip_verb(&action).is_err());
                    assert!(v.pending.is_some());

                    // 仅在内存中模拟日常宿主状态，轮盘仍保存到本测试的临时目录。
                    v.test_data = false;
                    v.select_wheel(v.wheels.wheels[0].id.clone(), cx);
                    v.select_wheel_cell((1, 0), cx);
                    assert_eq!(v.eaclip_setup(), Some(Setup::Enable));
                    assert!(v.inline_eaclip_setup(cx).is_some());
                    v.plugins
                        .simulate_eaclip_install(Err("缺少运行文件".into()));
                    v.eaclip_changing = true;
                    assert_eq!(v.eaclip_setup(), Some(Setup::Preparing));
                    v.check_listener_fallback(false);
                    v.finish_eaclip(Err("连接失败".into()), cx);
                    assert_eq!(v.eaclip_setup(), Some(Setup::Repair));
                    v.check_listener_fallback(false);
                    assert_eq!(v.eaclip_status.as_deref(), Some("连接失败"));
                    assert_eq!(v.wheel_cell, Some((1, 0)));
                    v.plugins
                        .simulate_eaclip_install(Ok(semver::Version::new(0, 34, 8)));
                    assert!(v.inline_eaclip_setup(cx).is_none());
                    v.check_listener_fallback(true);
                    v.check_panel_direct_status();
                    for (index, verb) in [Verb::NewNote, Verb::SearchFavorites, Verb::OpenFavorites]
                        .into_iter()
                        .enumerate()
                    {
                        if index > 0 {
                            v.select_wheel_cell((1, index as u8), cx);
                        }
                        v.put_wheel_eaclip(verb, cx);
                        let saved = crate::wheels::Wheels::load(&settings::path()).unwrap();
                        let expected = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
                        assert!(
                            saved.wheels[0]
                                .slots
                                .iter()
                                .any(|s| s.label == verb.wheel_label() && s.action == expected),
                            "{:?}",
                            v.error
                        );
                        assert!(!v.executor.is_plugin_running(ID));
                    }
                    assert_eq!(v.action_search.read(cx).text(), "搜索收藏");
                    // 本档没有连接器。书签由 EaClip 自行发现连接，网页收藏必须先准备完成。
                    let bookmarks = PluginActionRef::eaclip(Verb::Bookmarks);
                    assert!(v.eaclip_verb(&bookmarks).is_ok());
                    assert!(v
                        .wheel_action_setup(&ActionSpec::Plugin(bookmarks), cx)
                        .is_some());
                    let page = PluginActionRef::eaclip(Verb::CollectPage);
                    assert!(v.eaclip_verb(&page).unwrap_err().contains("连接器"));
                    let link = PluginActionRef::eaclip(Verb::SavePageLink);
                    assert!(v.eaclip_verb(&link).unwrap_err().contains("连接器"));
                    let selected = PluginActionRef::eaclip(Verb::SaveSelectedLink);
                    assert_eq!(v.eaclip_verb(&selected), Ok(Verb::SaveSelectedLink));
                    assert!(v
                        .wheel_editor_unavailable(&ActionSpec::Plugin(selected))
                        .is_none());
                    v.choose_wheel_application("code.exe", cx);
                    v.copy_wheel_layout(false, cx);
                    v.select_wheel_cell((1, 3), cx);
                    let before = crate::wheels::Wheels::load(&settings::path()).unwrap();
                    assert!(before.wheels[0]
                        .override_for_process(Some("code.exe"))
                        .is_some());
                    v.put_wheel_eaclip(Verb::CollectPage, cx);
                    assert!(v
                        .error
                        .as_deref()
                        .is_some_and(|error| error.contains("Chrome 布局")));
                    assert_eq!(
                        before,
                        crate::wheels::Wheels::load(&settings::path()).unwrap()
                    );
                    assert_eq!(v.wheel_cell, Some((1, 3)));
                    assert!(v.install_events.is_none());
                    v.check_direct_review(cx);
                    v.check_search_switch(cx);
                    v.check_eaclip_alternatives(cx);
                    v.check_legacy_entries(cx);
                    v.check_edit_layout(cx);
                    v.plugins
                        .simulate_eaclip_install(Ok(semver::Version::new(0, 34, 14)));
                    // 隐藏的主窗口不可能是点击来源。按钮不得临时选择正在使用的前台应用。
                    let bindings = v.triggers.bindings().to_vec();
                    let draft = v.pending.clone();
                    assert!(v.can_run_eaclip());
                    assert!(v.workspace_target(w).is_err());
                    for verb in [
                        Verb::FileMenu,
                        Verb::ClipShow,
                        Verb::ClipToggle,
                        Verb::ClipboardMenu,
                        Verb::WindowMenu,
                        Verb::TextMenu,
                        Verb::SearchClipboard,
                    ] {
                        v.action_error = None;
                        v.run_eaclip(PluginActionRef::eaclip(verb), w, cx);
                        assert_eq!(
                            v.action_error.as_ref().map(|(_, s)| s.as_str()),
                            Some(crate::selection_actions::MENU_TARGET_CHANGED)
                        );
                        assert!(!v.executor.is_plugin_running(ID));
                    }
                    assert_eq!(v.triggers.bindings(), bindings.as_slice());
                    assert_eq!(v.pending, draft);
                    v.action_error = None;
                    v.eaclip_busy = true;
                    v.run_eaclip(PluginActionRef::eaclip(Verb::FileMenu), w, cx);
                    assert!(v.action_error.is_none());
                    assert!(!v.executor.is_plugin_running(ID));
                    v.eaclip_busy = false;
                    v.eaclip_update = Some(semver::Version::new(0, 34, 15));
                    drop(v.render_extensions(cx));
                    v.eaclip_update = None;
                    v.clear_pending();
                    v.selected = None;
                    v.load_selected_message(cx);
                    let before = v.triggers.bindings().to_vec();
                    v.draft_eaclip_shortcut(Verb::ClipToggle, cx);
                    let history = v.pending.clone().expect("应生成历史快捷键草稿");
                    assert_eq!(
                        history.keyboard.matching,
                        omnitrigger_core::KeyboardMatching::ObservedModifiers
                    );
                    assert_eq!(
                        omnitrigger_windows::format_trigger(&history).replace(' ', ""),
                        "Ctrl+Shift+Q"
                    );
                    assert_eq!(
                        v.draft_action,
                        ActionSpec::Plugin(PluginActionRef::eaclip(Verb::ClipToggle))
                    );
                    v.draft_eaclip_shortcut(Verb::FileMenu, cx);
                    assert_eq!(v.pending.as_ref(), Some(&history));
                    v.clear_pending();
                    v.draft_eaclip_shortcut(Verb::FileMenu, cx);
                    let menu = v.pending.as_ref().unwrap();
                    assert_eq!(
                        omnitrigger_windows::format_trigger(menu).replace(' ', ""),
                        "CapsLock+M"
                    );
                    assert_eq!(
                        v.draft_action,
                        ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu))
                    );
                    assert_eq!(v.triggers.bindings(), before.as_slice());
                    assert!(!v.executor.is_plugin_running(ID));
                    v.check_wheel_policy_ui(cx);
                    v.check_eaclip_recording(&recording_path, cx);
                    v.test_data = true;
                })
                .unwrap();
            cx.spawn(async move |cx| {
                tx.send(()).unwrap();
                cx.update(|cx| cx.quit()).unwrap();
            })
            .detach();
        });
    rx.recv().unwrap();
    assert!(!crate::plugins::Plugins::load(&config)
        .unwrap()
        .eaclip_enabled());
}
