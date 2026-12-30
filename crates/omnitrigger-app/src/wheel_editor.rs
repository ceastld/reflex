//! 自定义轮盘的管理页：轮盘本身就是编辑器，点格子添加或修改动作；保存与验证由应用层统一处理。
use crate::theme::rgb;
use crate::wheel_workspace::{
    chrome_links, ring_geometry, slot_at, view_geometry, Preset, WheelScope, RING_NAMES,
    WHEEL_PRESETS,
};
use crate::{
    button, caption, icon, small, theme,
    wheels::{WheelAccent, WheelDefinition},
    ActionSpec, Context, Div, Icon, Page, Tone, Workspace,
};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, Stateful,
};
use std::{cell::Cell, rc::Rc};

/// 编辑页轮盘舞台的边长范围（逻辑像素），按窗口高度在其间取值。
const STAGE_RANGE: (f32, f32) = (340., 540.);
/// 右侧面板宽度；面板文字保持单行短句，避免滚动列中自动换行被量高。
const PANEL_WIDTH: f32 = 360.;
/// 编辑页的分隔线、说明文字与色块，与轮盘舞台的平面配色一致。
const LINE: u32 = theme::DIVIDER;
const MUTED: u32 = theme::TEXT_MUTED;
const FAINT: u32 = theme::TEXT_FAINT;
const TILE: u32 = theme::ROW;
const TILE_EDGE: u32 = theme::BORDER;

fn accent_color(accent: WheelAccent) -> u32 {
    match accent {
        WheelAccent::Mint => theme::ACCENT,
        WheelAccent::Violet => theme::VIOLET,
        WheelAccent::Amber => theme::RECORD,
    }
}

fn action_text(action: &ActionSpec) -> String {
    match action {
        ActionSpec::Notification => "显示提示".into(),
        ActionSpec::SendShortcut(shortcut) => format!("发送 {}", shortcut.display()),
        ActionSpec::Window(action) => format!("窗口 · {}", action.display()),
        ActionSpec::AdjustSystem(action) => action.display(),
        ActionSpec::Local(action) => action.summary(),
        ActionSpec::Invoke(call) => format!("动作包 · {} / {}", call.package_id, call.action_id),
        ActionSpec::Browser(action) => format!("浏览器 · {}", action.label()),
        ActionSpec::Selection(action) => action.detail(),
        ActionSpec::External(action) => format!("外部动作 · 依赖 {}", action.provider),
        ActionSpec::Command(_) => "运行程序 / 脚本".into(),
        ActionSpec::Plugin(reference) if reference.plugin_id == crate::eaclip::ID => {
            crate::action_detail(action)
        }
        ActionSpec::Plugin(_) => "插件动作".into(),
        ActionSpec::ShowPanel => "打开触发面板".into(),
        ActionSpec::ShowSearch => "打开 / 收起快速搜索".into(),
        ActionSpec::ShowWheel(_) => "打开轮盘".into(),
        ActionSpec::EditWheel {} => "编辑当前轮盘布局".into(),
    }
}

/// 格子的大致方向，0 格在正上方顺时针排列；只用于提示，不显示内部编号。
pub(crate) fn direction_name(sector: u8, (sectors, half_step): (u8, bool)) -> &'static str {
    const NAMES: [&str; 8] = [
        "正上", "右上", "正右", "右下", "正下", "左下", "正左", "左上",
    ];
    let turn = (f32::from(sector) + if half_step { 0.5 } else { 0. }) / f32::from(sectors);
    NAMES[(turn * 8.).round() as usize % 8]
}

/// 下划线文字按钮，用于次要操作。
fn link(id: impl Into<gpui::ElementId>, label: impl Into<gpui::SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .text_size(px(12.))
        .text_color(rgb(theme::TEXT_DIM))
        .underline()
        .cursor_pointer()
        .hover(|style| style.text_color(rgb(theme::TEXT_SOFT)))
        .child(label.into())
}

fn panel_title(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

fn label(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

fn divider() -> Div {
    div().h(px(1.)).bg(rgb(LINE))
}

/// 分段切换中的一项：选中项为浅底亮字，其余透明。
fn segment(
    id: impl Into<gpui::ElementId>,
    text: impl Into<gpui::SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(14.))
        .py(px(8.))
        .rounded(px(10.))
        .text_size(px(14.))
        .cursor_pointer()
        .when(active, |el| {
            el.bg(rgb(theme::SURFACE_HI)).text_color(rgb(theme::TEXT))
        })
        .when(!active, |el| {
            el.text_color(rgb(MUTED))
                .hover(|style| style.text_color(rgb(theme::TEXT_SOFT)))
        })
        .child(text.into())
}

/// 面板中的浅色块：常用动作、执行内容等。
fn tile() -> Div {
    div()
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(TILE_EDGE))
        .bg(rgb(TILE))
}

fn alert(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .p(px(12.))
        .rounded(px(10.))
        .bg(theme::tint_fill(theme::RECORD, 0.13, 0.04))
        .border_1()
        .border_color(theme::hsla(theme::RECORD, 0.3))
        .text_size(px(12.))
        .text_color(rgb(theme::RECORD_TEXT))
        .child(icon(Icon::Alert, 15., theme::RECORD))
        .child(div().flex_1().min_w_0().child(text.into()))
}

impl Workspace {
    /// 顶部切换轮盘与呼出方式，左侧轮盘即编辑器，右侧面板随选中的格子变化。
    pub(super) fn render_wheels(&self, (width, height): (f32, f32), cx: &mut Context<Self>) -> Div {
        let can_edit = self.wheels_error.is_none() && !self.recording;
        let wheel = self
            .wheel_selected
            .as_deref()
            .and_then(|id| self.wheels.wheels.iter().find(|wheel| wheel.id == id));
        // 筛选时只提示配置变动，退出后再重新载入绑定和场景。
        let filtering = self.filtering_wheel();
        let banner = match (&self.binding_reload_notice, filtering) {
            (Some(notice), true) => Some(alert(self.error.as_ref().unwrap_or(notice).clone())),
            _ => self.render_banner(cx),
        };
        // 舞台以外的固定高度：页边距、顶栏、移动提示与状态栏，另加横幅、错误和应用范围行；
        // 宽度扣除侧栏、页边距与右侧面板。
        let overhead = 200.
            + if banner.is_some() { 66. } else { 0. }
            + if self.wheels_error.is_some() { 60. } else { 0. }
            + if wheel.is_some_and(|wheel| !self.wheel_scope_choices(wheel).is_empty()) {
                46.
            } else {
                0.
            };
        let stage = (height - overhead)
            .min(width - PANEL_WIDTH - 262.)
            .clamp(STAGE_RANGE.0, STAGE_RANGE.1);
        // 筛选期间只编辑副本草稿。切盘、切范围或点轮盘都会重载编辑器并清空草稿。
        if let Some((list, panel)) = self.filtered_wheel_panels(cx) {
            let Some(wheel) = wheel else {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(caption("原轮盘已不存在，请取消后重新选择。"))
                    .child(
                        button("cancel-stale-copy", "取消另存", Tone::Secondary, true).on_click(
                            cx.listener(|this, _, _, cx| {
                                if this.filtering_wheel() {
                                    this.wheel_replacements = None;
                                    cx.notify();
                                }
                            }),
                        ),
                    );
            };
            let preview = list.unwrap_or_else(|| self.filtered_wheel_stage(wheel, stage, cx));
            return div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .children(banner)
                .when_some(self.wheels_error.clone(), |el, error| {
                    el.child(alert(error))
                })
                .child(self.wheel_editor_columns(preview, panel, cx));
        }
        if let Some(picker) = &self.chrome_picker {
            return self.render_chrome_picker(picker, stage, cx);
        }
        if let Some((preview, view)) = self
            .wheel_preview
            .as_ref()
            .and_then(|preview| self.wheel_view().map(|view| (preview, view)))
        {
            let slot = preview.selected_slot(&view);
            let hint = match slot {
                Some(slot) => match self.wheel_editor_unavailable(&slot.action) {
                    Some(reason) => caption(reason).text_color(rgb(theme::RECORD)),
                    None if self.wheel_scope.is_some() => {
                        caption("仅预览布局。请在目标应用里呼出轮盘以执行动作。")
                    }
                    None if matches!(slot.action, ActionSpec::Notification) => {
                        caption("已显示测试提示。")
                    }
                    None => caption("要验证此动作的实际效果，请在启用监听的配置档触发轮盘。"),
                },
                None if preview.selected.is_some() => caption("这个方位没有配置动作。"),
                None => caption("点选轮盘上的格子，查看它对应的动作。"),
            };
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(panel_title(format!(
                            "试用轮盘 · {}",
                            self.wheel_scope
                                .as_ref()
                                .map_or_else(|| view.name.clone(), WheelScope::label)
                        )))
                        .child(
                            button("end-wheel-preview", "结束试用", Tone::Secondary, true)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.wheel_preview = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .items_center()
                        .flex()
                        .gap(px(24.))
                        .child(self.wheel_cell_stage(
                            &view,
                            &view_geometry(&view),
                            stage,
                            can_edit,
                            cx,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .when_some(slot, |el, slot| {
                                    el.child(panel_title(slot.label.clone()))
                                        .child(label(action_text(&slot.action)))
                                })
                                .child(hint),
                        ),
                );
        }
        let mut tabs = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(12.))
            .bg(rgb(theme::SURFACE));
        for (index, item) in self.wheels.wheels.iter().enumerate() {
            let id = item.id.clone();
            let active = wheel.is_some_and(|wheel| wheel.id == item.id);
            tabs = tabs.child(
                segment(("wheel-tab", index as u64), item.name.clone(), active)
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_wheel(id.clone(), cx))),
            );
        }
        tabs = tabs.child(
            segment("create-wheel", "＋ 新建", false).on_click(cx.listener(
                move |this, _, _, cx| {
                    if can_edit {
                        this.create_wheel(cx);
                    }
                },
            )),
        );
        let header = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .pb(px(14.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().flex_1().min_w_0().flex().child(tabs))
            .when_some(wheel, |el, wheel| {
                el.child(self.wheel_trigger_bar(wheel, cx))
            });
        let content = match wheel {
            Some(wheel) => self.wheel_editor_content(wheel, stage, cx),
            None => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .child(theme::icon_tile(Icon::Layers, theme::ACCENT, 56.))
                .child(panel_title(if self.wheels_error.is_some() {
                    "轮盘配置无法载入"
                } else {
                    "还没有轮盘"
                }))
                .when(self.wheels_error.is_none(), |el| {
                    el.child(
                        button("empty-create-wheel", "新建轮盘", Tone::Primary, can_edit).when(
                            can_edit,
                            |button| {
                                button.on_click(cx.listener(|this, _, _, cx| this.create_wheel(cx)))
                            },
                        ),
                    )
                })
                .child(self.wheel_file_actions(cx)),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .pl(px(20.))
            .pr(px(24.))
            .pt(px(6.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .when(!self.wheels.wheels.is_empty(), |el| el.child(header))
            .children(banner)
            .when_some(self.wheels_error.clone(), |el, error| {
                el.child(alert(error))
            })
            .child(content)
    }

    fn wheel_file_actions(&self, cx: &mut Context<Self>) -> Div {
        let actions = div().flex().items_center().gap(px(14.));
        if self.recording {
            return actions
                .opacity(0.45)
                .child(caption("高级：编辑 JSON"))
                .child(caption("重新载入"));
        }
        actions
            .child(
                link("open-wheels-file", "高级：编辑 JSON")
                    .on_click(cx.listener(|this, _, _, cx| this.open_wheels_file(cx))),
            )
            .child(
                link("reload-wheels", "重新载入")
                    .on_click(cx.listener(|this, _, _, cx| this.reload_wheels(cx))),
            )
    }

    /// 呼出方式与试用：已有绑定时显示组合并可跳转修改，没有时引导设置。
    fn wheel_trigger_bar(&self, wheel: &WheelDefinition, cx: &mut Context<Self>) -> Div {
        let can_edit = self.wheels_error.is_none() && !self.recording;
        if self.wheel_layout_copy.is_some() {
            return div().flex_none().child(
                small(button(
                    "preview-source-layout",
                    "试用来源布局",
                    Tone::Secondary,
                    can_edit,
                ))
                .when(can_edit, |button| {
                    button.on_click(cx.listener(|this, _, _, cx| {
                        this.preview_wheel(cx);
                    }))
                }),
            );
        }
        let binding = self.displayed_wheel_binding(wheel);
        let app = self
            .wheel_scope_for(wheel)
            .as_ref()
            .and_then(WheelScope::process)
            .is_some();
        let trigger = binding.map_or_else(
            || "未设置".to_string(),
            |binding| {
                let combo = omnitrigger_windows::format_trigger(&binding.spec);
                if binding.enabled {
                    combo
                } else {
                    format!("{combo}（已停用）")
                }
            },
        );
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(MUTED))
                    .child("呼出方式："),
            )
            .child(
                div()
                    .id("wheel-trigger-combo")
                    .max_w(px(260.))
                    .truncate()
                    .tooltip(theme::text_tooltip(trigger.clone().into()))
                    .text_size(px(13.))
                    .text_color(rgb(theme::TEXT))
                    .child(trigger),
            )
            .child(
                link(
                    "bind-wheel",
                    if binding.is_some() {
                        "更改"
                    } else if app {
                        "仅为此应用设置"
                    } else {
                        "设置"
                    },
                )
                .text_size(px(13.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if can_edit {
                        this.bind_wheel(cx);
                    }
                })),
            )
            .child(
                small(button("preview-wheel", "试一试", Tone::Secondary, can_edit)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if can_edit {
                            this.preview_wheel(cx);
                        }
                    }),
                ),
            )
    }

    fn choose_editor_scope(&mut self, scope: Option<WheelScope>, cx: &mut Context<Self>) {
        if self.inventory_open() {
            self.switch_inventory_scope(scope, cx);
        } else {
            self.set_wheel_scope(scope, cx);
        }
    }

    fn wheel_scene_hint(
        &self,
        wheel: &WheelDefinition,
        scene: &str,
        stage: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        if wheel.app_overrides.is_empty() {
            return label("改动只在此场景生效，其余格子沿用通用动作").text_size(px(12.));
        }
        let application =
            crate::wheel_scenes::named_scene_application(wheel, &self.wheel_scenes, scene)
                .map(str::to_owned);
        let target = application.as_ref().map_or_else(
            || "在“用于”中选择应用布局".to_owned(),
            |name| format!("编辑 {name} 中的此场景"),
        );
        let scene = scene.to_owned();
        div()
            .flex()
            .flex_col()
            .items_center()
            .max_w(px(stage))
            .child(label("此处编辑通用布局的场景槽位，应用专用布局优先。").text_size(px(12.)))
            .child(
                link("wheel-scene-app-layout", target.clone())
                    .max_w_full()
                    .truncate()
                    .tooltip(theme::text_tooltip(target.into()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(process) = &application {
                            this.choose_editor_scope(
                                Some(WheelScope::AppScene {
                                    process: process.clone(),
                                    name: scene.clone(),
                                }),
                                cx,
                            );
                        } else {
                            this.wheel_scope_open = true;
                            this.wheel_scope_scroll.scroll_to_item(1);
                            cx.notify();
                        }
                    })),
            )
    }

    fn wheel_editor_content(
        &self,
        wheel: &WheelDefinition,
        stage: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let can_edit = self.wheels_error.is_none() && !self.recording;
        let tint = accent_color(wheel.accent);
        let view = self.wheel_view().unwrap_or_else(|| wheel.clone());
        let geometry = view_geometry(&view);
        let scope = self.wheel_scope_for(wheel);
        let scope_choices = self.wheel_scope_choices(wheel);
        let mut stage_column = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.));
        if !scope_choices.is_empty() {
            // 应用与场景范围用下拉选择，再多也只占一行。
            let current = scope
                .as_ref()
                .map_or_else(|| "通用".into(), WheelScope::label);
            let open = self.wheel_scope_open;
            let mut options = div()
                .id("wheel-scope-options")
                .w(px(254.))
                .max_h(px(280.))
                .overflow_y_scroll()
                .track_scroll(&self.wheel_scope_scroll)
                .p(px(4.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(theme::BORDER_MID))
                .bg(rgb(TILE))
                .shadow(theme::lift(0.45))
                .occlude()
                .flex()
                .flex_col()
                .gap(px(2.));
            let choices = std::iter::once(None).chain(scope_choices.into_iter().map(Some));
            let mut selected_index = 0;
            for (index, choice) in choices.enumerate() {
                let active = choice == scope;
                if active {
                    selected_index = index;
                }
                let name = choice
                    .as_ref()
                    .map_or_else(|| "通用".into(), WheelScope::label);
                options = options.child(
                    div()
                        .id(("wheel-scope", index as u64))
                        .flex_none()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(7.))
                        .text_size(px(13.))
                        .truncate()
                        .cursor_pointer()
                        .when(active, |el| el.bg(rgb(theme::SURFACE_HI)))
                        .hover(|style| style.bg(rgb(theme::SURFACE)))
                        .tooltip(theme::text_tooltip(name.clone().into()))
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_editor_scope(choice.clone(), cx);
                        })),
                );
            }
            stage_column = stage_column.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(label("用于"))
                    .child(
                        div()
                            .relative()
                            .child(
                                div()
                                    .id("wheel-scope-toggle")
                                    .w(px(254.))
                                    .tooltip(theme::text_tooltip(current.clone().into()))
                                    .px(px(10.))
                                    .py(px(7.))
                                    .rounded(px(10.))
                                    .border_1()
                                    .border_color(if open {
                                        theme::hsla(tint, 0.8)
                                    } else {
                                        rgb(theme::BORDER_MID).into()
                                    })
                                    .bg(rgb(theme::SIDEBAR))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .text_size(px(13.))
                                    .cursor_pointer()
                                    .child(div().min_w_0().truncate().child(current))
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(rgb(MUTED))
                                            .child(if open { "▲" } else { "▼" }),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.wheel_scope_open = !this.wheel_scope_open;
                                        if this.wheel_scope_open {
                                            this.wheel_scope_scroll.scroll_to_item(selected_index);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .when(open, |el| {
                                let menu = anchored().offset(point(px(0.), px(4.))).child(options);
                                el.child(deferred(menu).with_priority(1))
                            }),
                    ),
            );
        }
        let moving_label = self
            .wheel_moving
            .then(|| {
                self.wheel_slot_selected
                    .and_then(|slot| view.slots.get(slot))
            })
            .flatten()
            .map(|slot| slot.label.clone());
        // 提示条占固定高度，出现与消失时轮盘位置不变。
        let hint = div()
            .h(px(38.))
            .flex()
            .items_center()
            .when(!self.wheel_moving, |el| match &scope {
                Some(WheelScope::Scene(name)) => {
                    el.child(self.wheel_scene_hint(wheel, name, stage, cx))
                }
                Some(WheelScope::AppScene { process, name }) => {
                    let text = if crate::wheel_workspace::application_scene_matches(
                        &self.wheel_scenes,
                        process,
                        name,
                    ) {
                        "只编辑此应用的场景格，其余格子沿用原布局"
                    } else {
                        "此场景未匹配该应用，请核对场景范围"
                    };
                    let parent = WheelScope::App(process.clone());
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .max_w(px(stage))
                            .child(label(text).text_size(px(12.)))
                            .child(link("wheel-scene-parent", "返回应用布局").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.choose_editor_scope(Some(parent.clone()), cx);
                                }),
                            )),
                    )
                }
                Some(WheelScope::App(process)) => {
                    let name = omnitrigger_core::canonical_process_name(process);
                    let text = if name.is_some_and(|name| {
                        self.excluded_applications.saved().names().contains(&name)
                    }) {
                        "应用在全局黑名单中，呼出组合不会生效".to_owned()
                    } else if self.wheel_layout_copy.is_some() {
                        "这里显示来源布局的普通格，场景格会一并套用".into()
                    } else if let Some(binding) = self.displayed_wheel_binding(wheel) {
                        let spec = &binding.spec;
                        let scope = crate::settings::process_scope_label(&spec.process_scope, None);
                        if !spec.pointer_scope.is_global() || !spec.conditions.is_empty() {
                            format!("呼出范围 · {scope}，另有触发条件")
                        } else {
                            format!("呼出范围 · {scope}。编辑格子只影响此应用")
                        }
                    } else {
                        "此应用还没有呼出组合，可在右上角设置".into()
                    };
                    el.child(
                        label(text.clone())
                            .id("wheel-app-hint")
                            .max_w(px(stage))
                            .truncate()
                            .text_size(px(12.))
                            .tooltip(theme::text_tooltip(text.into())),
                    )
                }
                _ => el,
            })
            .when_some(moving_label, |el, name| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(rgb(theme::mix(
                            theme::resolve_color(tint),
                            theme::resolve_color(theme::SIDEBAR),
                            0.12,
                        )))
                        .border_1()
                        .border_color(theme::hsla(tint, 0.45))
                        .text_color(rgb(if theme::is_dark() {
                            theme::mix(tint, 0xffffff, 0.55)
                        } else {
                            theme::resolve_color(tint)
                        }))
                        .text_size(px(13.))
                        .child(format!("点选新位置，“{name}”会移过去（有动作就互换）"))
                        .child(link("cancel-wheel-move", "取消").on_click(
                            cx.listener(|this, _, _, cx| this.set_wheel_moving(false, cx)),
                        )),
                )
            });
        stage_column = stage_column
            .child(hint)
            .child(self.wheel_cell_stage(&view, &geometry, stage, can_edit, cx));

        let panel = if let Some(change) = &self.wheel_history_change {
            self.wheel_history_panel(change, can_edit, cx)
        } else {
            match self.wheel_cell {
                Some(cell) if self.wheel_slot_selected.is_some() && !self.wheel_replacing => {
                    self.wheel_edit_panel(&view, cell, &geometry, can_edit, cx)
                }
                Some(cell) => self.wheel_add_panel(&view, cell, &geometry, can_edit, cx),
                None if self.wheel_layout_copy.is_some() => self.layout_copy_panel(cx),
                None if self.wheel_replacements.is_some() => self.wheel_external_panel(wheel, cx),
                None => self.wheel_home_panel(wheel, &view, can_edit, cx),
            }
        };
        self.wheel_editor_columns(stage_column, panel, cx)
    }

    fn filtered_wheel_stage(
        &self,
        wheel: &WheelDefinition,
        stage: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let original;
        let (title, view) = if let Some(copy) = self.filtered_preview() {
            ("副本预览", copy)
        } else {
            original = self.wheel_view();
            ("原轮盘", original.as_ref().unwrap_or(wheel))
        };
        let scope = self.wheel_scope.as_ref();
        let name = scope.map_or_else(|| "通用布局".into(), WheelScope::label);
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(panel_title(title).flex_none())
            .when_some(self.filtered_quick_entry(cx), |el, button| el.child(button))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .max_w(px(stage))
                    .gap(px(6.))
                    .child(
                        label(name.clone())
                            .id("filtered-scope")
                            .min_w_0()
                            .truncate()
                            .tooltip(theme::text_tooltip(name.into())),
                    )
                    .when(matches!(scope, Some(WheelScope::App(_))), |el| {
                        el.child(caption("· 仅展示普通格").flex_none())
                    }),
            )
            .child(self.wheel_cell_stage(view, &view_geometry(view), stage, false, cx))
    }

    fn wheel_editor_columns(&self, stage_column: Div, panel: Div, cx: &mut Context<Self>) -> Div {
        let footer = div()
            .flex_none()
            .pl(px(28.))
            .pt(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(div().text_size(px(12.)).text_color(rgb(FAINT)).child(
                if self.inventory_open() {
                    "只读核对"
                } else if self.wheel_replacements.is_some()
                    || self.wheel_layout_copy.is_some()
                    || self.wheel_history_change.is_some()
                {
                    "确认后保存"
                } else {
                    "改动自动保存"
                },
            ))
            .when(!self.filtering_wheel(), |el| {
                el.child(self.wheel_file_actions(cx))
            });
        let scroll_id = if self.wheel_history_change.is_some() {
            "wheel-history-confirm"
        } else if self.wheel_layout_copy.is_some() {
            crate::wheel_workspace::layout_copy::SCROLL_ID
        } else {
            self.wheel_replacements
                .as_ref()
                .map_or("wheel-editor-content", |panel| panel.scroll_id())
        };
        let scroll = div()
            .id(scroll_id)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pl(px(28.))
            .pt(px(10.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .child(panel);
        let aside = div()
            .w(px(PANEL_WIDTH))
            .flex_none()
            .h_full()
            .min_h_0()
            .border_l_1()
            .border_color(rgb(LINE))
            .flex()
            .flex_col()
            .child(self.smooth_scroll.wrap(scroll_id, scroll).with_scrollbar())
            .child(footer);
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(stage_column)
            .child(aside)
    }

    /// 只读图不监听点击和悬停。编辑时空格显示“＋”，移动中点目标格完成移动。
    pub(crate) fn wheel_cell_stage(
        &self,
        view: &WheelDefinition,
        geometry: &crate::radial_wheel::RingGeometry,
        size: f32,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let bounds = Rc::new(Cell::new(None));
        let chrome = self.chrome_picker.clone().filter(|_| can_edit);
        let read_only =
            (self.chrome_picker.is_some() && chrome.is_none()) || self.filtering_wheel();
        let selected = match &chrome {
            Some(picker) => picker.moving_cell(),
            None => self
                .wheel_preview
                .as_ref()
                .map_or(self.wheel_cell, |preview| preview.selected),
        };
        let moving = if chrome.is_some() {
            selected.is_some()
        } else {
            !read_only && self.wheel_preview.is_none() && self.wheel_moving
        };
        let stage = crate::radial_wheel::editor_stage(
            view,
            geometry,
            if read_only { None } else { selected },
            if read_only { None } else { self.wheel_hover },
            moving,
            read_only,
            |index| {
                view.slots.get(index).is_some_and(|slot| {
                    if self.chrome_picker.is_some() {
                        slot.scene.is_none()
                            && self.action_unavailable_reason(&slot.action).is_none()
                    } else {
                        self.wheel_editor_unavailable(&slot.action).is_none()
                    }
                })
            },
            size,
            bounds.clone(),
        );
        if read_only {
            return div().id("wheel-read-only-stage").flex_none().child(stage);
        }
        let geometry = *geometry;
        let hover_bounds = bounds.clone();
        div()
            .id("wheel-cell-stage")
            .flex_none()
            .when(can_edit, |el| el.cursor_pointer())
            .child(stage)
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let cell = hover_bounds.get().and_then(|stage| {
                    let point = (
                        f32::from(event.position.x - stage.origin.x),
                        f32::from(event.position.y - stage.origin.y),
                    );
                    crate::radial_wheel::editor_hit(&geometry, size, point)
                });
                if this.wheel_hover != cell {
                    this.wheel_hover = cell;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.wheel_hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let Some(stage) = bounds.get() else {
                        return;
                    };
                    let point = (
                        f32::from(event.position.x - stage.origin.x),
                        f32::from(event.position.y - stage.origin.y),
                    );
                    // 挑选器的点击只更新本次草稿，不进入通用编辑器或执行格子动作。
                    if let Some(picker) = &chrome {
                        if let Some(cell) = crate::radial_wheel::editor_hit(&geometry, size, point)
                        {
                            this.pick_chrome_cell(picker, cell, cx);
                        }
                        return;
                    }
                    if this.chrome_picker.is_some() {
                        return;
                    }
                    if this.wheel_preview.is_none() {
                        this.wheel_scope_open = false;
                    }
                    if !can_edit {
                        cx.notify();
                        return;
                    }
                    if let Some(cell) = crate::radial_wheel::editor_hit(&geometry, size, point) {
                        if this.wheel_preview.is_some() {
                            this.preview_wheel_cell(cell, cx);
                        } else {
                            this.select_wheel_cell(cell, cx);
                        }
                    }
                }),
            )
    }

    /// 未选格子时：用法提示、每圈格数，以及轮盘名称与颜色。
    fn wheel_home_panel(
        &self,
        wheel: &WheelDefinition,
        view: &WheelDefinition,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let tip = |key: &'static str, text: &'static str| {
            div()
                .flex()
                .gap(px(6.))
                .text_size(px(14.))
                .child(div().text_color(rgb(theme::TEXT)).child(key))
                .child(div().text_color(rgb(theme::TEXT_MUTED)).child(text))
        };
        let mut rings = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(label("每圈格数"));
        for (ring, name) in RING_NAMES.iter().enumerate() {
            let ring = ring as u8;
            let Some((sectors, _)) = ring_geometry(view, ring) else {
                continue;
            };
            let used = view
                .slots
                .iter()
                .filter(|slot| slot.position.is_some_and(|position| position.ring == ring))
                .count();
            let (can_less, can_more) = (can_edit && sectors > 2, can_edit && sectors < 16);
            rings = rings.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().w(px(44.)).text_size(px(14.)).child(*name))
                    .child(
                        small(button(
                            ("wheel-ring-less", u64::from(ring)),
                            "−",
                            Tone::Secondary,
                            can_less,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if can_less {
                                this.resize_wheel_ring(ring, -1, cx);
                            }
                        })),
                    )
                    .child(
                        div()
                            .w(px(48.))
                            .flex()
                            .justify_center()
                            .text_size(px(14.))
                            .child(format!("{sectors} 格")),
                    )
                    .child(
                        small(button(
                            ("wheel-ring-more", u64::from(ring)),
                            "+",
                            Tone::Secondary,
                            can_more,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if can_more {
                                this.resize_wheel_ring(ring, 1, cx);
                            }
                        })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(format!("已放 {used} 个")),
                    ),
            );
        }
        let mut colors = div().flex().items_center().gap(px(8.));
        for (index, accent) in [WheelAccent::Mint, WheelAccent::Violet, WheelAccent::Amber]
            .into_iter()
            .enumerate()
        {
            let color = accent_color(accent);
            let active = wheel.accent == accent;
            colors = colors.child(
                div()
                    .id(("wheel-accent", index as u64))
                    .size(px(26.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_2()
                    .border_color(theme::hsla(color, if active { 0.9 } else { 0. }))
                    .when(can_edit, |el| el.cursor_pointer())
                    .child(theme::dot(color, 16.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if can_edit {
                            this.set_wheel_accent(accent, cx);
                        }
                    })),
            );
        }
        let references = self.triggers.bindings().iter().filter(|binding|
            matches!(&binding.action, ActionSpec::ShowWheel(reference) if reference.wheel_id == wheel.id)
        ).count();
        let can_remove = can_edit && references == 0;
        let scope = self.wheel_scope_for(wheel);
        let application = scope
            .as_ref()
            .and_then(WheelScope::process)
            .and_then(|process| wheel.override_for_process(Some(process)));
        let inside_scene = matches!(scope, Some(WheelScope::AppScene { .. }));
        let copy_label = application.map_or_else(
            || "复制通用布局".into(),
            |app| format!("复制 {} 布局", app.process),
        );
        let externals = wheel
            .slots
            .iter()
            .chain(wheel.app_overrides.iter().flat_map(|app| &app.slots))
            .filter(|slot| matches!(slot.action, ActionSpec::External(_)))
            .count();
        let panel = div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .when(!inside_scene, |el| {
                el.child(
                    self.application_layout_panel(wheel, copy_label, can_edit, cx)
                        .children(application.map(|app| {
                            self.wheel_reset_control(
                                &wheel.id,
                                &app.process,
                                app.slots.len(),
                                can_edit,
                                cx,
                            )
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button(
                            "wheel-inventory-open",
                            "动作清单",
                            Tone::Secondary,
                            can_edit,
                        )
                        .flex_1()
                        .when(can_edit, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                this.open_inventory(cx);
                            }))
                        }),
                    )
                    .when(externals > 0, |el| {
                        el.child(
                            button(
                                "wheel-dependencies",
                                format!("外部动作 · 全盘 {externals} 格"),
                                Tone::Secondary,
                                can_edit,
                            )
                            .when(can_edit, |button| {
                                button.on_click(cx.listener(|this, _, _, cx| {
                                    this.process_picker.close(cx);
                                    this.wheel_reset_pending = None;
                                    this.wheel_replacements = Some(Default::default());
                                    this.smooth_scroll.cancel("wheel-editor-content");
                                    this.reset_external_scroll();
                                    cx.notify();
                                }))
                            }),
                        )
                    }),
            )
            .child(divider());
        if let Some(WheelScope::AppScene { name, .. }) = &scope {
            let owned = view
                .slots
                .iter()
                .filter(|s| s.scene.as_ref() == Some(name))
                .count();
            let mut panel = panel
                .child(panel_title(format!(
                    "专属 {owned} 格 · 沿用 {} 格",
                    view.slots.len() - owned
                )))
                .child(caption(
                    "点空格添加动作。给沿用格改名或更换动作，只会新增本场景的专属格。",
                ));
            for (index, slot) in view.slots.iter().enumerate() {
                let Some(pos) = slot.position.filter(|_| slot.scene.as_ref() == Some(name)) else {
                    continue;
                };
                let cell = (pos.ring, pos.sector);
                let place = format!(
                    "{} · 第 {} 格",
                    RING_NAMES[usize::from(pos.ring)],
                    pos.sector + 1
                );
                let shown = scope.clone();
                let id = wheel.id.clone();
                panel = panel.child(
                    tile()
                        .flex_none()
                        .p(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .truncate()
                                        .child(slot.label.clone()),
                                )
                                .child(caption(place)),
                        )
                        .child(
                            small(button(
                                ("wheel-edit-scene-cell", index),
                                "编辑",
                                Tone::Secondary,
                                can_edit,
                            ))
                            .when(can_edit, |el| {
                                el.on_click(cx.listener(move |this, _, _, cx| {
                                    if this.wheel_scope == shown
                                        && this.wheel_selected.as_ref() == Some(&id)
                                        && this.wheel_cell.is_none()
                                        && !this.recording
                                        && this.wheels_error.is_none()
                                    {
                                        this.select_wheel_cell(cell, cx);
                                        this.smooth_scroll.reset("wheel-editor-content");
                                    }
                                }))
                            }),
                        ),
                );
            }
            return panel;
        }
        panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(tip("空格子", "→ 添加动作"))
                    .child(tip("已有动作", "→ 改名、移动或移除")),
            )
            .child(rings)
            .child(divider())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("轮盘名称"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(self.wheel_name.clone()))
                            .child(
                                small(button("save-wheel-name", "保存", Tone::Secondary, can_edit))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if can_edit {
                                            this.save_wheel_name(cx);
                                        }
                                    })),
                            ),
                    )
                    .child(colors),
            )
            .when(application.is_none(), |el| {
                el.child(
                    link(
                        "remove-wheel",
                        if references == 0 {
                            "删除这个轮盘".to_string()
                        } else {
                            format!("有 {references} 条呼出绑定在用，不能删除")
                        },
                    )
                    .text_color(rgb(if can_remove { 0xf0a0a0 } else { FAINT }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if can_remove {
                            this.remove_wheel(cx);
                        }
                    })),
                )
            })
    }

    fn application_layout_panel(
        &self,
        wheel: &WheelDefinition,
        copy_label: String,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut common = div().flex().flex_wrap().gap(px(6.));
        for (name, process) in [
            ("Chrome", "chrome.exe"),
            ("Edge", "msedge.exe"),
            ("VS Code", "Code.exe"),
            ("桌面", "@desktop"),
        ] {
            let selected = matches!(self.wheel_scope.as_ref(), Some(WheelScope::App(current)) if current.eq_ignore_ascii_case(process));
            common = common.child(
                small(button(
                    process,
                    name,
                    if selected {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    },
                    can_edit,
                ))
                .when(can_edit, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_wheel_application(process, cx);
                    }))
                }),
            );
        }
        let panel = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(panel_title("应用专属布局"))
            .child(label("切换应用时，同一轮盘可以显示不同的动作。"))
            .child(common)
            .child(self.single_process_input("wheel-pick-process", &self.wheel_copy_target, cx));
        let input = self.wheel_copy_target.read(cx).text_ref().trim();
        let panel = panel.when(self.can_begin_chrome_picker(cx), |el| {
            el.child(
                small(button(
                    "choose-chrome-actions",
                    "挑选 Chrome 动作…",
                    Tone::Secondary,
                    true,
                ))
                .on_click(cx.listener(|this, _, _, cx| this.begin_chrome_picker(cx))),
            )
        });
        if !can_edit {
            return panel;
        }
        if input.is_empty() {
            if self.wheel_reset_pending.is_some() {
                return panel;
            }
            // 场景格也属于此应用的筛选范围，按原布局计数，不按左侧可见格计数。
            let application = match &self.wheel_scope {
                Some(WheelScope::App(process)) => wheel.override_for_process(Some(process)),
                _ => None,
            };
            let count = application
                .into_iter()
                .flat_map(|app| &app.slots)
                .filter(|slot| matches!(slot.action, ActionSpec::External(_)))
                .count();
            return panel
                .when(count > 0, |panel| {
                    panel.child(
                        small(button(
                            "filter-application-copy",
                            format!("精简此应用… · {count} 格"),
                            Tone::Secondary,
                            true,
                        ))
                        .tooltip(theme::text_tooltip(
                            "按格名预选可用内置动作。默认只带入此应用，核对后另存，原轮盘不变。"
                                .into(),
                        ))
                        .on_click(cx.listener(|this, _, _, cx| this.start_application_copy(cx))),
                    )
                })
                .when(self.has_layout_targets(), |panel| {
                    panel.child(
                        small(button(
                            "layout-copy",
                            "套用到其他轮盘…",
                            Tone::Secondary,
                            true,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| this.begin_layout_copy(cx))),
                    )
                });
        }
        let target = match crate::wheels::application_target(input) {
            Ok(target) => target,
            Err(error) => return panel.child(caption(error).text_color(rgb(theme::DANGER_TEXT))),
        };
        if let Some(app) = wheel.override_for_process(Some(&target)) {
            let name = app.process.clone();
            return panel.child(
                button("open-existing-layout", "编辑已有布局", Tone::Primary, true).on_click(
                    cx.listener(move |this, _, _, cx| this.choose_wheel_application(&name, cx)),
                ),
            );
        }
        let browser = matches!(
            target.to_ascii_lowercase().as_str(),
            "chrome.exe" | "msedge.exe" | "firefox.exe" | "brave.exe" | "vivaldi.exe"
        );
        panel
            .child(label(format!("为 {target} 创建布局")).truncate())
            .when(browser, |el| {
                el.child(
                    button(
                        "new-browser-layout",
                        "使用浏览器常用动作",
                        Tone::Primary,
                        true,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.copy_wheel_layout(true, cx))),
                )
                .child(caption("上方新标签，下方关闭标签，左右后退和前进。"))
            })
            .child(
                button(
                    "copy-wheel-layout",
                    "",
                    if browser {
                        Tone::Secondary
                    } else {
                        Tone::Primary
                    },
                    true,
                )
                .child(div().min_w_0().truncate().child(copy_label))
                .on_click(cx.listener(|this, _, _, cx| this.copy_wheel_layout(false, cx))),
            )
    }

    fn wheel_reset_control(
        &self,
        wheel_id: &str,
        process: &str,
        slots: usize,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = (wheel_id.to_owned(), process.to_owned());
        if self.wheel_reset_pending.as_ref() != Some(&target) {
            return div().child(
                small(button(
                    "use-shared-layout",
                    "改用通用布局…",
                    Tone::Secondary,
                    can_edit,
                ))
                .when(can_edit, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.wheel_reset_pending = Some(target.clone());
                        cx.notify();
                    }))
                }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(caption(format!(
                "移除 {process} 的专用布局（{slots} 个槽位）后，该应用将使用通用布局。"
            )))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        small(button("cancel-layout-reset", "取消", Tone::Secondary, true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.wheel_reset_pending = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        small(button(
                            "confirm-layout-reset",
                            "移除专用布局",
                            Tone::Danger,
                            can_edit,
                        ))
                        .when(can_edit, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_wheel_layout_reset(cx);
                            }))
                        }),
                    ),
            )
    }

    fn wheel_chrome_actions(&self, can_edit: bool, cx: &mut Context<Self>) -> Div {
        use crate::wheel_workspace::chrome_links::{BLANK, INCOGNITO, LINKS};
        let mut buttons = div().flex().flex_wrap().gap(px(6.));
        for (index, link) in LINKS.into_iter().enumerate() {
            buttons = buttons.child(
                small(button(
                    ("wheel-chrome-link", index as u64),
                    link.label,
                    Tone::Secondary,
                    can_edit,
                ))
                .when(can_edit, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| this.put_chrome_page(&link, cx)))
                }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label("Chrome · 当前窗口"))
            .child(buttons)
            .child(caption(if self.browser_connector_ui.installed() {
                "在普通网页中触发，复制结果会替换剪贴板。"
            } else {
                "可以先放入格子，使用前需连接 Chrome。"
            }))
            .when_some(self.inline_browser_setup(cx), |el, setup| el.child(setup))
            .child(divider())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        small(button(
                            "wheel-chrome-blank",
                            BLANK.label,
                            Tone::Secondary,
                            can_edit,
                        ))
                        .when(can_edit, |el| {
                            el.on_click(
                                cx.listener(|this, _, _, cx| this.put_chrome_page(&BLANK, cx)),
                            )
                        }),
                    )
                    .child(caption("在原窗口新建 about:blank，保留原标签页。").flex_1()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        small(button(
                            "wheel-chrome-incognito",
                            INCOGNITO.label,
                            Tone::Secondary,
                            can_edit,
                        ))
                        .when(can_edit, |el| {
                            el.on_click(
                                cx.listener(|this, _, _, cx| this.put_chrome_page(&INCOGNITO, cx)),
                            )
                        }),
                    )
                    .child(caption("在无痕窗口打开当前网址，保留原页。").flex_1()),
            )
    }

    fn wheel_history_panel(
        &self,
        change: &Rc<crate::wheel_workspace::history::Change>,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let scope = change
            .scope
            .as_ref()
            .map_or_else(|| "通用".into(), WheelScope::label);
        let Some(position) = change.source.position else {
            return div();
        };
        let place = format!(
            "{} · {} · 第 {} 格",
            scope,
            RING_NAMES[usize::from(position.ring)],
            position.sector + 1
        );
        let old = match &change.source.action {
            ActionSpec::Invoke(_) => "原动作包的输入和数据目录不会带到新动作。",
            ActionSpec::Command(_) => "原程序的参数和工作目录不会带到新动作。",
            ActionSpec::External(_) if change.verb == crate::eaclip::Verb::FileMenu => {
                "替换后直接打开 EaClip 文件菜单，原外部命令和参数不再使用。"
            }
            ActionSpec::External(_) if change.verb.is_clipboard() => {
                "替换后改用 EaClip 剪贴板，不再调用原 Quicker 命令。"
            }
            _ => return div(),
        };
        let destination = match (self.test_data, change.verb) {
            (false, crate::eaclip::Verb::FileMenu) =>
                "在资源管理器或 Windows 原生桌面触发时，会将选中路径传给 EaClip。其他应用打开普通菜单。",
            (false, crate::eaclip::Verb::ClipShow) =>
                "日常 EaClip 0.34.13+（GPUI）再次触发仍保持打开。数据来源可能不同，不会迁移或删除旧数据。",
            (false, crate::eaclip::Verb::ClipToggle) =>
                "切换日常 EaClip 剪贴板，窗口已展开并处于活动状态时会收起。数据来源可能不同，不会迁移或删除旧数据。",
            (true, crate::eaclip::Verb::ClipToggle) => "只打开本档文本历史，不连接日常 EaClip。",
            (true, crate::eaclip::Verb::ClipShow) => "测试档不连接日常 EaClip，无法更换为此动作。",
            (true, _) => "只筛选本档文本历史，不连接日常 EaClip。",
            _ => "使用日常 EaClip，数据来源可能不同。不会迁移或删除旧数据。",
        };
        let effect = if change.inherited() {
            "保留格名，另存为当前场景专属动作。"
        } else if change.count() > 1 {
            "同时更换下方勾选的格子，分别保留格名和位置。"
        } else {
            "只更换这一格，保留格名和位置。"
        };
        let matches = self.history_matches(change, can_edit, cx);
        let confirm = if matches.is_some() {
            format!("确认更换 {} 格", change.count())
        } else {
            "确认更换".into()
        };
        let setup = self.wheel_eaclip_setup(cx);
        let unavailable = self.wheel_editor_unavailable(&change.action());
        let enabled = can_edit && setup.is_none() && unavailable.is_none();
        let change = Rc::clone(change);
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(panel_title("确认更换动作"))
            .child(
                tile()
                    .flex()
                    .flex_col()
                    .p(px(12.))
                    .gap(px(7.))
                    .child(label(place).truncate())
                    .child(div().truncate().child(change.source.label.clone()))
                    .child(label(format!(
                        "改用 EaClip · {}",
                        change.verb.wheel_label()
                    ))),
            )
            .child(caption(effect))
            .child(caption(old))
            .child(caption(destination))
            .when_some(setup, |el, setup| el.child(setup))
            .when_some(unavailable, |el, reason| {
                el.child(caption(reason).text_color(rgb(theme::DANGER_TEXT)))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        small(button(
                            "confirm-wheel-history",
                            confirm,
                            Tone::Primary,
                            enabled,
                        ))
                        .when(enabled, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.confirm_history_change(&change, cx)
                            }))
                        }),
                    )
                    .child(link("cancel-wheel-history", "取消").on_click(
                        cx.listener(|this, _, _, cx| this.set_wheel_replacing(false, cx)),
                    )),
            )
            .when_some(matches, |el, list| el.child(divider()).child(list))
    }

    fn wheel_eaclip_choices(&self, can_edit: bool, cx: &mut Context<Self>) -> Div {
        use crate::eaclip::{Verb, HISTORY_VERBS, WHEEL_VERBS};
        let rows = div().flex().flex_col().gap(px(8.)).child(label("EaClip"));
        let setup = self.wheel_eaclip_setup(cx);
        let ready = setup.is_none();
        let mut buttons = div().flex().flex_wrap().gap(px(6.));
        let mut verbs = HISTORY_VERBS.to_vec();
        verbs.extend(WHEEL_VERBS);
        let chrome = self.wheel_scope.as_ref().is_some_and(WheelScope::is_chrome);
        let file_layout = self
            .wheel_scope
            .as_ref()
            .and_then(WheelScope::process)
            .is_some_and(|name| chrome_links::files_mismatch(Some(name), None).is_none());
        verbs.sort_by_key(|verb| match verb {
            Verb::SaveSelectedFiles if file_layout => 0,
            Verb::SavePageLink if chrome => 0,
            Verb::CollectPage if chrome => 1,
            Verb::CollectSelection if chrome => 2,
            Verb::CollectCopy if chrome => 3,
            Verb::ClipToggle | Verb::ClipShow => 4,
            _ => 5,
        });
        for (index, verb) in verbs.into_iter().enumerate() {
            let reference = crate::plugins::PluginActionRef::eaclip(verb);
            let reason = self.wheel_editor_unavailable(&ActionSpec::Plugin(reference));
            let enabled = can_edit && ready && reason.is_none();
            let hint = reason.or_else(|| chrome_links::eaclip_hint(verb).map(str::to_owned));
            let button = small(button(
                ("wheel-eaclip", index as u64),
                if verb == Verb::ClipToggle {
                    "切换剪贴板历史"
                } else {
                    verb.wheel_label()
                },
                Tone::Secondary,
                enabled,
            ))
            .when_some(hint, |el, why| el.tooltip(theme::text_tooltip(why.into())))
            .when(enabled, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| this.put_wheel_eaclip(verb, cx)))
            });
            buttons = buttons.child(button);
        }
        rows.when_some(setup, |el, setup| el.child(setup))
            .child(buttons)
            .when(ready && self.test_data, |el| {
                el.child(caption("本档仅支持文本历史和历史筛选，不连接日常 EaClip。"))
            })
            .when(ready && !self.test_data, |el| {
                let warning = caption("“选中收藏”只读文字。“复制选区收藏”发送 Ctrl+C，会改写剪贴板。");
                el.child(warning.text_color(rgb(theme::RECORD)))
                    .when(file_layout, |el| el.child(caption(chrome_links::SAVE_FILES_HINT)))
                    .child(caption("Chrome 普通网页可存为链接，“网页收藏”则生成文字草稿。书签菜单需扩展的书签权限。"))
            })
    }

    /// 空格子或更换动作：常用动作一键放入，也可填写快捷键、本地动作或复制已有触发器。
    fn wheel_add_panel(
        &self,
        view: &WheelDefinition,
        (ring, sector): (u8, u8),
        geometry: &crate::radial_wheel::RingGeometry,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let tint = accent_color(view.accent);
        let place = format!(
            "{} · {}",
            RING_NAMES[usize::from(ring)],
            direction_name(sector, geometry[usize::from(ring)])
        );
        let mut presets = div().grid().grid_cols(2).gap(px(8.));
        for (index, (name, preset)) in WHEEL_PRESETS.iter().enumerate() {
            let hint = match preset {
                Preset::Keys(keys) => *keys,
                Preset::Window(_) => "窗口",
                Preset::SearchSelection => "Google",
                Preset::OpenSelection => "多选",
                Preset::EditWheel => "当前布局",
            };
            presets = presets.child(
                tile()
                    .id(("wheel-preset", index as u64))
                    .min_w_0()
                    .px(px(12.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .when(matches!(preset, Preset::EditWheel), |el| {
                        el.tooltip(theme::text_tooltip(
                            "从这个格子打开它所在的轮盘布局。已有编辑会保留。".into(),
                        ))
                    })
                    .when(
                        matches!(preset, Preset::SearchSelection | Preset::OpenSelection),
                        |el| {
                            let ActionSpec::Selection(action) =
                                crate::wheel_workspace::preset_action(preset)
                            else {
                                return el;
                            };
                            el.tooltip(theme::text_tooltip(action.description().into()))
                        },
                    )
                    .when(can_edit, |el| {
                        el.cursor_pointer().hover(|style| {
                            style
                                .border_color(theme::hsla(tint, 0.9))
                                .bg(rgb(theme::mix(
                                    theme::resolve_color(tint),
                                    theme::resolve_color(TILE),
                                    0.08,
                                )))
                        })
                    })
                    .child(div().min_w_0().truncate().child(*name))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(rgb(FAINT))
                            .child(hint),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if can_edit {
                            this.put_wheel_preset(index, cx);
                        }
                    })),
            );
        }
        let candidates: Vec<_> = self
            .triggers
            .bindings()
            .iter()
            .filter(|binding| {
                !matches!(
                    binding.action,
                    ActionSpec::ShowPanel | ActionSpec::ShowWheel(_)
                )
            })
            .collect();
        let mut sources = div()
            .id("wheel-source-list")
            .max_h(px(180.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.));
        for binding in &candidates {
            let id = binding.spec.id;
            let mismatch = self.wheel_page_mismatch(&binding.action);
            let selectable = can_edit && mismatch.is_none();
            sources = sources.child(
                div()
                    .id(("wheel-source-binding", id))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .when_some(mismatch, |el, reason| {
                        el.opacity(0.5).tooltip(theme::text_tooltip(reason.into()))
                    })
                    .when(selectable, |el| {
                        el.cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::SURFACE)))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(binding.message.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(120.))
                            .truncate()
                            .text_color(rgb(theme::TEXT_FAINT))
                            .child(action_text(&binding.action)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if selectable {
                            this.put_wheel_binding(id, cx);
                        }
                    })),
            );
        }
        let chrome = self.wheel_scope.as_ref().is_some_and(WheelScope::is_chrome)
            && self
                .wheel_page_mismatch(&chrome_links::BLANK.action())
                .is_none();
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(panel_title(if self.wheel_replacing {
                        "更换动作"
                    } else {
                        "放一个动作"
                    }))
                    .child(label(place)),
            )
            .when(chrome, |el| {
                el.child(self.wheel_chrome_actions(can_edit, cx))
                    .child(self.wheel_eaclip_choices(can_edit, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("常用，点一下就放好"))
                    .child(presets),
            )
            .when(!chrome, |el| {
                el.child(self.wheel_eaclip_choices(can_edit, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("或者，填写自己的快捷键"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.wheel_slot_shortcut.clone()),
                            )
                            .child(
                                small(button(
                                    "put-wheel-shortcut",
                                    "放这里",
                                    Tone::Primary,
                                    can_edit,
                                ))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if can_edit {
                                            this.put_wheel_shortcut(cx);
                                        }
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                link("put-wheel-local", "改用本地动作（打开网址、运行程序等）").on_click(
                    cx.listener(move |this, _, _, cx| {
                        if can_edit {
                            this.put_wheel_local_action(cx);
                        }
                    }),
                ),
            )
            .when(!candidates.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(label("或复制已有触发器的动作"))
                        .child(self.smooth_scroll.wrap("wheel-source-list", sources)),
                )
            })
            .child(if self.wheel_replacing {
                link("cancel-wheel-replace", "不换了")
                    .on_click(cx.listener(|this, _, _, cx| this.set_wheel_replacing(false, cx)))
            } else {
                link("deselect-wheel-cell", "取消")
                    .on_click(cx.listener(|this, _, _, cx| this.deselect_wheel_cell(cx)))
            })
    }

    /// 单格和替换确认共用准备入口。先解决动作宿主，再处理浏览器连接。
    pub(crate) fn wheel_action_setup(
        &self,
        action: &ActionSpec,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if matches!(action, ActionSpec::Plugin(reference) if reference.plugin_id == crate::eaclip::ID)
        {
            if let Some(setup) = self.inline_eaclip_setup(cx) {
                return Some(setup);
            }
        }
        if chrome_links::uses_connector(action) {
            return self.inline_browser_setup(cx);
        }
        None
    }

    /// 已有动作的格子：改名（离开时自动保存）、更换、移动或移除。
    fn wheel_edit_panel(
        &self,
        view: &WheelDefinition,
        (ring, sector): (u8, u8),
        geometry: &crate::radial_wheel::RingGeometry,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(slot) = slot_at(view, ring, sector).map(|index| &view.slots[index]) else {
            return div();
        };
        let place = format!(
            "{} · {}",
            RING_NAMES[usize::from(ring)],
            direction_name(sector, geometry[usize::from(ring)])
        );
        let local = matches!(slot.action, ActionSpec::Local(_));
        let legacy = self.legacy_slot_entry(slot, can_edit, cx);
        let unavailable = self.wheel_editor_unavailable(&slot.action).map(|reason| {
            if legacy.is_some() {
                "旧入口不可用，可直接更换。".to_owned()
            } else {
                reason
            }
        });
        let scene = self.wheel_scope.as_ref().and_then(WheelScope::scene);
        let inherited = scene.is_some_and(|name| Some(name) != slot.scene.as_deref());
        let can_move = can_edit && !inherited;
        let can_remove = can_move && (view.slots.len() > 1 || scene.is_some());
        let setup = if self.wheel_page_mismatch(&slot.action).is_none() {
            self.wheel_action_setup(&slot.action, cx)
        } else {
            None
        };
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(label(place))
            .when(inherited, |el| {
                el.child(caption("沿用格。改名或更换会新增当前场景的专属格。"))
            })
            .when(!inherited && scene.is_some(), |el| {
                el.child(caption("场景专属格。移除后恢复原布局。"))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("名称"))
                    .child(self.wheel_slot_label.clone()),
            )
            .child(
                tile()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(label("执行").text_size(px(12.)))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .truncate()
                                    .child(action_text(&slot.action)),
                            )
                            .when_some(unavailable, |el, error| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(theme::RECORD))
                                        .child(error),
                                )
                            }),
                    )
                    .child(
                        small(button(
                            "replace-wheel-action",
                            "更换",
                            Tone::Secondary,
                            can_edit,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if can_edit {
                                this.set_wheel_replacing(true, cx);
                            }
                        })),
                    ),
            )
            .children(legacy)
            .when_some(setup, |el, setup| el.child(setup))
            .when_some(
                match &slot.action {
                    ActionSpec::Plugin(reference) => crate::eaclip::Verb::from_reference(reference)
                        .and_then(chrome_links::eaclip_hint),
                    _ => None,
                },
                |el, hint| el.child(caption(hint)),
            )
            .when_some(
                match &slot.action {
                    ActionSpec::Selection(action) => Some(action),
                    _ => None,
                },
                |el, action| {
                    use crate::selection_actions::SearchSite;
                    let Some(draft) = action.with_search_url(self.wheel_search_url.read(cx).text())
                    else {
                        return el.child(caption(action.description()));
                    };
                    let current = SearchSite::of(&draft);
                    let hint = if &draft == action {
                        caption(action.description())
                    } else if let Err(reason) = draft.validate() {
                        caption(reason).text_color(rgb(theme::RECORD))
                    } else {
                        caption(format!("尚未保存。保存后{}", draft.description()))
                            .text_color(rgb(theme::ACCENT_2))
                    };
                    el.child(hint.w_full())
                        .when(can_edit, |el| {
                            el.child(Self::search_site_tabs(
                                "wheel-search-site",
                                current,
                                cx,
                                move |this, site, cx| {
                                    if this.wheel_cell == Some((ring, sector))
                                        && this.wheels_error.is_none()
                                    {
                                        this.wheel_search_url.update(cx, |input, cx| {
                                            input.set_text(site.template(), cx)
                                        });
                                    }
                                },
                            ))
                        })
                        .child(Self::input_field(
                            "搜索网址",
                            &self.wheel_search_url,
                            Some("用 %s 表示搜索词，保存后生效。"),
                        ))
                        .child(
                            small(button(
                                "save-wheel-search",
                                "保存搜索网址",
                                Tone::Secondary,
                                can_edit,
                            ))
                            .when(can_edit, |el| {
                                el.on_click(
                                    cx.listener(|this, _, _, cx| this.save_wheel_search(cx)),
                                )
                            }),
                        )
                },
            )
            .when(local, |el| {
                el.child(self.local_action_fields(true, cx)).child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            small(button(
                                "save-wheel-local",
                                "保存本地动作",
                                Tone::Primary,
                                can_edit,
                            ))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if can_edit {
                                        this.save_wheel_local(cx);
                                    }
                                },
                            )),
                        )
                        .child(
                            small(button("stop-wheel-local", "停止运行", Tone::Danger, true))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.stop_local_action(true, cx)),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("move-wheel-cell", "移动", Tone::Secondary, can_move)
                            .flex_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if can_move {
                                    this.set_wheel_moving(true, cx);
                                }
                            })),
                    )
                    .child(
                        button("remove-wheel-cell", "移除", Tone::Danger, can_remove)
                            .flex_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if can_remove {
                                    this.remove_wheel_cell(cx);
                                }
                            })),
                    ),
            )
            .child(
                link("deselect-wheel-cell", "完成")
                    .on_click(cx.listener(|this, _, _, cx| this.deselect_wheel_cell(cx))),
            )
    }

    /// 触发器动作编辑区中的轮盘选择器，保留缺失引用以便明确修复。
    pub(super) fn draft_wheel_fields(&self, cx: &mut Context<Self>) -> Div {
        let selected = match &self.draft_action {
            ActionSpec::ShowWheel(reference) => Some(reference.wheel_id.as_str()),
            _ => None,
        };
        let missing =
            selected.is_some_and(|id| !self.wheels.wheels.iter().any(|wheel| wheel.id == id));
        let mut fields = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(caption("选择触发后要打开的轮盘"));
        for (index, wheel) in self.wheels.wheels.iter().enumerate() {
            let id = wheel.id.clone();
            let active = selected == Some(wheel.id.as_str());
            let tint = accent_color(wheel.accent);
            fields = fields.child(
                div()
                    .id(("draft-wheel-choice", index as u64))
                    .p(px(11.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if active {
                        theme::hsla(tint, 0.55)
                    } else {
                        rgb(theme::BORDER).into()
                    })
                    .bg(if active {
                        theme::tint_fill(tint, 0.17, 0.04)
                    } else {
                        rgb(theme::BACKGROUND).into()
                    })
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(theme::dot(tint, 7.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .truncate()
                                    .child(wheel.name.clone()),
                            )
                            .child(caption(format!("{} 个动作槽位", wheel.slots.len()))),
                    )
                    .when(active, |el| el.child(icon(Icon::Check, 14., tint)))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.choose_draft_wheel(id.clone(), cx)),
                    ),
            );
        }
        fields
            .when(missing, |el| {
                el.child(alert(
                    "引用的轮盘已不存在。请选择一个可用轮盘后保存此绑定。",
                ))
            })
            .when(self.wheels.wheels.is_empty(), |el| {
                el.child(caption("还没有可用轮盘，请先进入轮盘管理创建。"))
            })
            .when_some(self.wheels_error.clone(), |el, error| {
                el.child(alert(error))
            })
            .child(
                button(
                    "manage-draft-wheel",
                    "管理轮盘",
                    Tone::Secondary,
                    !self.recording,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.recording {
                        this.page = Page::Wheels;
                        cx.notify();
                    }
                })),
            )
            .child(caption(
                "轮盘内容由轮盘管理统一保存；呼出组合由当前触发绑定管理。",
            ))
    }
}
