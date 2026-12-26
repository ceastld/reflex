//! 插件库只取账号授权的清单。用户指定版本后才下载，安装与执行是两个独立操作。
use crate::{
    action_packages, button, caption, card,
    cloud_plugins::{self as cloud, Pairing, Plugin},
    heading, icon_button, icon_tile, settings, small, status_pill,
    theme::{self, rgb, Tone},
    ActionSpec, Icon, Page, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div, FontWeight};
use std::time::{Duration, Instant};
use uuid::Uuid;

const WORKSHOP: &str = "https://alinko.cc/reflex?mode=plugin";

#[derive(Default, PartialEq, Eq)]
enum Job {
    #[default]
    Idle,
    Refresh,
    Connect,
    Poll,
    Disconnect,
    Install(Uuid),
    Check,
}

#[derive(Default)]
pub(super) struct Library {
    connected: bool,
    plugins: Vec<Plugin>,
    pairing: Option<Pairing>,
    next: Option<Instant>,
    job: Job,
    serial: u64,
    notice: Option<(String, bool)>,
}

impl Library {
    pub fn connected(&self) -> bool {
        self.connected
    }

    fn load(&mut self, plugins: Option<Vec<Plugin>>) {
        self.pairing = None;
        self.next = None;
        self.connected = plugins.is_some();
        self.plugins = plugins.unwrap_or_default();
        self.notice = None;
    }

    fn ready(&self) -> bool {
        self.job == Job::Idle
    }
}

impl Workspace {
    // 取消连接可以打断正在等待网络的轮询。迟到的回复不能覆盖后续操作。
    fn cloud_task<T: Send + 'static>(
        &mut self,
        job: Job,
        cx: &mut Context<Self>,
        request: impl FnOnce() -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let state = &mut self.cloud;
        let cancelling_poll = state.job == Job::Poll && job == Job::Disconnect;
        if !state.ready() && !cancelling_poll {
            return;
        }
        state.job = job;
        state.serial += 1;
        let serial = state.serial;
        let task = cx.background_executor().spawn(async move {
            request().map_err(|error| (error, cloud::current(&settings::path()).unwrap_or(false)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.cloud;
                if serial != state.serial {
                    return;
                }
                state.job = Job::Idle;
                match result {
                    Ok(value) => done(this, value, cx),
                    Err((error, connected)) => {
                        if !connected && state.pairing.is_none() {
                            state.load(None);
                        } else if state.pairing.is_some() {
                            state.next = Some(Instant::now() + Duration::from_secs(5));
                        } else {
                            state.connected = true;
                        }
                        state.notice = Some((error, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn refresh_cloud(&mut self, cx: &mut Context<Self>) {
        if self.cloud.pairing.is_some() || !self.mode.owns_input_engine() {
            return;
        }
        self.cloud_task(
            Job::Refresh,
            cx,
            || {
                let path = settings::path();
                cloud::current(&path)?
                    .then(|| cloud::list(&path))
                    .transpose()
            },
            |this, plugins, _| this.cloud.load(plugins),
        );
    }

    fn connect_cloud(&mut self, cx: &mut Context<Self>) {
        if self.cloud.connected || self.cloud.pairing.is_some() || self.recording {
            return;
        }
        self.cloud_task(
            Job::Connect,
            cx,
            || {
                let pairing = cloud::begin()?;
                let opened = omnitrigger_windows::open_target(&pairing.url).is_ok();
                Ok((pairing, opened))
            },
            |this, (pairing, opened), _| {
                this.cloud.pairing = Some(pairing);
                this.cloud.next = Some(Instant::now() + Duration::from_secs(2));
                this.cloud.notice =
                    (!opened).then(|| ("无法打开默认浏览器，请重试。".into(), true));
            },
        );
    }

    pub(super) fn poll_cloud_pairing(&mut self, cx: &mut Context<Self>) {
        if !self.cloud.ready() || self.cloud.next.is_none_or(|at| Instant::now() < at) {
            return;
        }
        let Some(pairing) = self.cloud.pairing.clone() else {
            return;
        };
        if Instant::now() >= pairing.expires {
            self.disconnect_cloud(true, cx);
            return;
        }
        self.cloud_task(
            Job::Poll,
            cx,
            move || cloud::poll(&settings::path(), &pairing),
            |this, plugins, _| {
                if plugins.is_some() {
                    this.cloud.load(plugins);
                } else {
                    this.cloud.next = Some(Instant::now() + Duration::from_secs(2));
                    this.cloud.notice = None;
                }
            },
        );
    }

    fn disconnect_cloud(&mut self, expired: bool, cx: &mut Context<Self>) {
        let pairing = self.cloud.pairing.clone();
        self.cloud_task(
            Job::Disconnect,
            cx,
            move || {
                let path = settings::path();
                if let Some(pairing) = pairing {
                    cloud::cancel(&path, &pairing);
                    Ok(true)
                } else {
                    cloud::disconnect(&path)
                }
            },
            move |this, revoked, _| {
                this.cloud.load(None);
                if expired {
                    this.cloud.notice = Some(("本次连接已过期，请重新连接。".into(), true));
                } else if !revoked {
                    this.cloud.notice = Some((
                        "本机已断开，远端尚未撤销。可在 Alinko 的已连接设备中撤销。".into(),
                        true,
                    ));
                }
            },
        );
    }

    fn install_cloud(&mut self, plugin: Plugin, cx: &mut Context<Self>) {
        if self.recording
            || !self.cloud.connected
            || plugin.installed.is_some_and(|v| v >= plugin.version)
        {
            return;
        }
        self.cloud.notice = None;
        self.cloud_task(
            Job::Install(plugin.id),
            cx,
            move || {
                let config = settings::path();
                cloud::install(&config, &plugin)?;
                Ok((plugin, action_packages::components(&config)))
            },
            |this, (plugin, (catalog, runtimes)), _| {
                this.action_service.reload(catalog, runtimes);
                if let Some(item) = this.cloud.plugins.iter_mut().find(|p| p.id == plugin.id) {
                    item.installed = Some(plugin.version);
                }
                let verb = if plugin.installed.is_some() {
                    "已更新"
                } else {
                    "已安装"
                };
                this.cloud.notice = Some((
                    format!(
                        "{verb}「{}」 · v{}，可在动作库中离线使用。",
                        plugin.title, plugin.version
                    ),
                    false,
                ));
            },
        );
    }

    fn run_cloud(&mut self, plugin: Plugin, cx: &mut Context<Self>) {
        if self.recording || plugin.installed.is_none() {
            return;
        }
        self.cloud_task(
            Job::Check,
            cx,
            move || {
                let config = settings::path();
                let (catalog, runtimes) = action_packages::components(&config);
                cloud::verify(&config, &plugin, &catalog)?;
                Ok((plugin.call(), catalog, runtimes))
            },
            |this, (call, catalog, runtimes), cx| {
                if this.recording || this.page != Page::CloudPlugins {
                    return;
                }
                this.action_service.reload(catalog, runtimes);
                if let Some(reason) = this.package_unavailable_reason(&call) {
                    this.cloud.notice = Some((reason, true));
                } else if let Some(id) = this.draft_id(None) {
                    this.cloud.notice = None;
                    this.dispatch_action(id, ActionSpec::Invoke(call), cx);
                }
            },
        );
    }

    fn open_workshop(&mut self, url: &str, cx: &mut Context<Self>) {
        if omnitrigger_windows::open_target(url).is_err() {
            self.cloud.notice = Some(("无法打开默认浏览器。".into(), true));
            cx.notify();
        }
    }

    fn cloud_plugin_card(&self, plugin: &Plugin, index: usize, cx: &mut Context<Self>) -> Div {
        let busy = self.cloud.job == Job::Install(plugin.id);
        let enabled = self.cloud.ready() && !self.recording;
        let installed = plugin.installed;
        let available =
            plugin.local_issue.is_none() && installed.is_none_or(|v| v < plugin.version);
        let summary = match installed {
            None if plugin.local_issue.is_some() => {
                format!("云端 v{} · 本机目录需要检查", plugin.version)
            }
            None => format!("云端 v{} · 未安装", plugin.version),
            Some(local) if local < plugin.version => {
                format!("本机 v{local} · 云端 v{}", plugin.version)
            }
            Some(local) => format!("已安装 v{local}"),
        };
        let reason = plugin
            .local_issue
            .clone()
            .or_else(|| installed.and_then(|_| self.package_unavailable_reason(&plugin.call())));
        let url = format!("{WORKSHOP}&plugin={}", plugin.id);
        card()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_tile(
                        Icon::Layers,
                        if available {
                            theme::ACCENT
                        } else {
                            theme::ACCENT_2
                        },
                        38.,
                    ))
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
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(plugin.title.clone()),
                            )
                            .child(caption(summary)),
                    )
                    .child(
                        small(button(("cloud-edit", index), "继续编辑", Tone::Ghost, true))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.open_workshop(&url, cx)),
                            ),
                    )
                    .when(installed.is_some(), |row| {
                        let run = plugin.clone();
                        let call = plugin.call();
                        let name = plugin.title.clone();
                        row.child(
                            small(button(
                                ("cloud-bind", index),
                                "设置触发",
                                Tone::Secondary,
                                enabled && reason.is_none(),
                            ))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if this.cloud.ready() {
                                        this.choose_package(call.clone(), &name, cx);
                                    }
                                },
                            )),
                        )
                        .child(
                            small(icon_button(
                                ("cloud-run", index),
                                Icon::Play,
                                "运行",
                                if available {
                                    Tone::Secondary
                                } else {
                                    Tone::Primary
                                },
                                enabled && reason.is_none(),
                            ))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.run_cloud(run.clone(), cx)),
                            ),
                        )
                    })
                    .when(available, |row| {
                        let install = plugin.clone();
                        let label = if busy {
                            "处理中…"
                        } else if installed.is_some() {
                            "更新"
                        } else {
                            "安装"
                        };
                        row.child(
                            small(icon_button(
                                ("cloud-install", index),
                                Icon::ArrowDown,
                                label,
                                Tone::Primary,
                                enabled,
                            ))
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.install_cloud(install.clone(), cx),
                            )),
                        )
                    }),
            )
            .when_some(reason, |row, text| {
                row.child(caption(text).text_color(rgb(theme::RECORD_TEXT)))
            })
    }

    fn cloud_connection(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.cloud;
        let body = card().p(px(22.)).flex().flex_col().gap(px(14.));
        if let Some(pairing) = &state.pairing {
            let url = pairing.url.clone();
            return body
                .child(heading(
                    "在 Alinko 确认连接",
                    "请在 5 分钟内核对浏览器中的连接码，一致后再允许连接。",
                ))
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(26.))
                        .text_color(rgb(theme::ACCENT))
                        .child(pairing.code.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .child(
                            button("cloud-reopen", "重新打开浏览器", Tone::Secondary, true)
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.open_workshop(&url, cx)),
                                ),
                        )
                        .child(
                            button(
                                "cloud-cancel",
                                "取消",
                                Tone::Ghost,
                                state.job != Job::Disconnect,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.disconnect_cloud(false, cx)),
                            ),
                        ),
                );
        }
        let label = match state.job {
            Job::Connect => "正在连接…",
            Job::Refresh => "正在读取…",
            Job::Disconnect => "正在断开…",
            _ => "连接 Alinko",
        };
        body.child(icon_tile(Icon::Cloud, theme::ACCENT, 44.))
            .child(heading(
                "把自己做的插件带到桌面",
                "在 Alinko 插件工坊保存后，就能在这里安装、运行和设置快捷键。",
            ))
            .child(
                div().flex().child(
                    button(
                        "cloud-connect",
                        label,
                        Tone::Primary,
                        state.ready() && !self.recording,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.connect_cloud(cx))),
                ),
            )
            .child(caption(
                "插件库独立授权 30 天，只读取插件列表和代码，不读取对话或同步快捷键。",
            ))
    }

    pub(super) fn render_cloud(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.cloud;
        let connected = state.connected;
        let page = div().pt(px(6.)).pb(px(24.)).pl(px(20.)).pr(px(24.))
            .flex().flex_col().gap(px(14.))
            .child(div().flex().items_center().gap(px(10.))
                .child(heading("云端插件库", "Alinko · 我的插件").flex_1())
                .when(connected, |row| row
                    .child(button("cloud-logout", "断开连接", Tone::Ghost, state.ready())
                        .on_click(cx.listener(|this, _, _, cx| this.disconnect_cloud(false, cx))))
                    .child(icon_button("cloud-refresh", Icon::Refresh,
                        if state.job == Job::Refresh { "刷新中…" } else { "刷新" }, Tone::Secondary, state.ready())
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_cloud(cx)))))
                .child(icon_button("cloud-studio", Icon::Browser, "插件工坊", Tone::Secondary, true)
                    .on_click(cx.listener(|this, _, _, cx| this.open_workshop(WORKSHOP, cx)))))
            .children(self.render_banner(cx))
            .when_some(state.notice.as_ref(), |el, (text, failed)| {
                el.child(div().text_size(px(13.)).text_color(rgb(if *failed { theme::DANGER } else { theme::ACCENT_2 })).child(text.clone()))
            })
            .when(!connected, |el| el.child(self.cloud_connection(cx)))
            .when(connected, |el| {
                let installed_count = state.plugins.iter().filter(|p| p.installed.is_some()).count();
                el.child(div().flex().items_center().gap(px(10.))
                    .child(status_pill("已连接", theme::ACCENT_2))
                    .child(caption(format!("共 {} 个插件 · 本机已安装 {installed_count} 个", state.plugins.len()))))
                    .when(state.plugins.is_empty() && state.ready() && state.notice.is_none(), |el| el.child(card().p(px(22.)).child(
                        heading("还没有云端插件", "打开插件工坊，描述需求并预览，再点「保存到云端」。"))))
                    .when(!state.plugins.is_empty(), |el| el.child(
                        div().text_size(px(12.5)).text_color(rgb(theme::TEXT_MUTED))
                        .child("只安装可信代码。运行时 Node.js 可访问本机文件、网络和进程。更新后已有快捷键会使用新版。")))
                    .children(state.plugins.iter().enumerate().map(|(i, plugin)| self.cloud_plugin_card(plugin, i, cx)))
            });
        div()
            .id("cloud-library")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(page)
            .map(|el| self.smooth_scroll.wrap("cloud-library", el))
    }
}
