use super::{
    catalog::{COMMON, FAVORITES},
    chrome_links, Choice, Picker, SearchSite, Verb, SCROLL,
};
use crate::{
    button, caption, icon, small, theme, wheel_workspace::view_geometry, Context, Div, Icon, Tone,
    Workspace,
};
use gpui::{div, prelude::*, px, FontWeight};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Current,
    Separate,
    Inherit,
}

// 只调整显示顺序。勾选、事件和排位仍使用目录中的原始索引。
pub(super) fn display_groups(picker: &Picker) -> Vec<(usize, &[Choice])> {
    let mut groups = Vec::new();
    let mut start = 0;
    for group in picker.choices().chunk_by(|a, b| a.group == b.group) {
        groups.push((start, group));
        start += group.len();
    }
    groups.sort_by_key(|(_, group)| match group[0].group {
        name if Some(name) == picker.first_group => 0,
        "标签与导航" => 1,
        COMMON => 2,
        FAVORITES => 3,
        "EaClip" => 4,
        _ => 5,
    });
    groups
}

impl Workspace {
    fn change_chrome_pick(&mut self, shown: &Rc<Picker>, index: usize, cx: &mut Context<Self>) {
        if self.recording || !self.picker_shown(shown) {
            return;
        }
        let Some(choice) = shown.choices().get(index) else {
            return;
        };
        if !shown.picks()[index] && self.can_choose_chrome_action(choice).is_err() {
            return;
        }
        if let Some(picker) = self.chrome_picker.as_mut() {
            Rc::make_mut(picker).toggle(index);
            self.error = None;
            cx.notify();
        }
    }

    fn chrome_picker_mode(picker: &Picker) -> Mode {
        if picker.separate {
            Mode::Separate
        } else if picker.inheriting() {
            Mode::Inherit
        } else {
            Mode::Current
        }
    }

    pub(super) fn switch_chrome_mode(
        &mut self,
        shown: &Rc<Picker>,
        mode: Mode,
        cx: &mut Context<Self>,
    ) {
        if self.recording
            || !self.picker_shown(shown)
            || (mode == Mode::Inherit && shown.has_layout())
        {
            return;
        }
        if let Some(picker) = self.chrome_picker.as_mut() {
            let picker = Rc::make_mut(picker);
            picker.separate = mode == Mode::Separate;
            picker.set_inherit(mode == Mode::Inherit);
            self.wheel_hover = None;
            self.error = None;
            self.smooth_scroll.reset(SCROLL);
            cx.notify();
        }
    }

    fn chrome_picker_modes(&self, picker: &Rc<Picker>, cx: &mut Context<Self>) -> Div {
        let current = if picker.has_layout() {
            "补到空位"
        } else {
            "仅用所选"
        };
        let mut bar = div().flex().flex_none().gap(px(6.));
        for (mode, title) in [
            (Mode::Current, current),
            (Mode::Inherit, "沿用通用格"),
            (Mode::Separate, "独立新轮盘"),
        ] {
            if mode == Mode::Inherit && picker.has_layout() {
                continue;
            }
            let active = Self::chrome_picker_mode(picker) == mode;
            let shown = picker.clone();
            let tone = if active {
                Tone::Primary
            } else {
                Tone::Secondary
            };
            bar = bar.child(
                small(button(("chrome-mode", mode as usize), title, tone, true))
                    .flex_1()
                    .when(!active, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_chrome_mode(&shown, mode, cx);
                        }))
                    }),
            );
        }
        bar
    }

    fn chrome_search_sites(
        picker: &Rc<Picker>,
        current: SearchSite,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = picker.clone();
        Self::search_site_tabs(
            "chrome-search-site",
            Some(current),
            cx,
            move |this, site, cx| {
                if this.picker_shown(&shown) {
                    if let Some(picker) = this.chrome_picker.as_mut() {
                        Rc::make_mut(picker).set_search_site(site);
                        this.error = None;
                        cx.notify();
                    }
                }
            },
        )
    }

    fn chrome_collection_modes(picker: &Rc<Picker>, current: Verb, cx: &mut Context<Self>) -> Div {
        let mut tabs = theme::segments();
        for (id, label, verb) in [
            ("chrome-page-link", "收藏为链接", Verb::SavePageLink),
            ("chrome-page-text", "文字草稿", Verb::CollectPage),
        ] {
            let shown = picker.clone();
            let active = current == verb;
            tabs = tabs.child(
                theme::segment(id, label, active)
                    .flex_1()
                    .when(!active, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            if !this.recording && this.picker_shown(&shown) {
                                if let Some(picker) = this.chrome_picker.as_mut() {
                                    Rc::make_mut(picker).set_page_collection(verb);
                                    this.error = None;
                                    cx.notify();
                                }
                            }
                        }))
                    }),
            );
        }
        tabs
    }

    fn chrome_picker_choices(&self, picker: &Rc<Picker>, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap(px(13.));
        for (start, choices) in display_groups(picker) {
            let first = &choices[0];
            let group = first.group;
            let setup = if group == COMMON {
                self.inline_eaclip_setup(cx)
            } else {
                None
            };
            let mut common_error = None;
            let mut grid = div().grid().grid_cols(2).gap(px(6.));
            for (offset, choice) in choices.iter().enumerate() {
                let index = start + offset;
                let present = picker.present(choice);
                let picked = picker.picks()[index] && !present;
                let unavailable = self.can_choose_chrome_action(choice).err();
                if group == COMMON && setup.is_none() && common_error.is_none() {
                    common_error = unavailable.clone();
                }
                let enabled = !present && (picked || unavailable.is_none());
                let note = picker.reminder(choice);
                let hint = if present {
                    "普通格中已有相同动作，不会重复添加。".into()
                } else if unavailable.is_some() && setup.is_some() {
                    "请先在下方准备 EaClip，已勾选的动作会保留。".into()
                } else if let Some(reason) = unavailable {
                    reason
                } else if matches!(note, Some("同名" | "近似")) {
                    format!(
                        "已有同名或近似动作。勾选会另占空格，要替换请点原格。{}",
                        choice.hint
                    )
                } else {
                    choice.hint.to_owned()
                };
                let shown = picker.clone();
                let tint = if picked {
                    theme::ACCENT_2
                } else {
                    theme::BORDER_HI
                };
                grid = grid.child(
                    div()
                        .id(("pick-chrome", index))
                        .min_w_0()
                        .h(px(34.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .bg(theme::rgb(if picked {
                            theme::SURFACE_HI
                        } else {
                            theme::SURFACE
                        }))
                        .when(!enabled, |el| el.opacity(0.6))
                        .tooltip(theme::text_tooltip(hint.into()))
                        .child(
                            div()
                                .size(px(15.))
                                .rounded(px(4.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_1()
                                .border_color(theme::rgb(tint))
                                .when(picked, |el| el.child(icon(Icon::Check, 12., tint))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .child(choice.label),
                        )
                        .when_some(note, |el, note| el.child(caption(note).flex_none()))
                        .when(enabled, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(theme::rgb(theme::SURFACE_HI)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_chrome_pick(&shown, index, cx)
                                }))
                        }),
                );
            }
            let hint = match group {
                "选区搜索" if picker.present(first) => {
                    Some("普通格已有相同搜索动作，切到此站点会取消勾选。")
                }
                "选区搜索" => Some("运行时会把选中文字发送到所选站点。"),
                "Chrome 连接器" if !self.browser_connector_ui.installed() => {
                    Some("可先选好，运行前请在扩展页连接 Chrome。")
                }
                "Chrome 连接器" => Some("链接会写入剪贴板。无痕打开会重新加载网址。"),
                FAVORITES => Some(chrome_links::BOOKMARK_HINT),
                "EaClip" if self.test_data => Some("测试档不连接日常 EaClip。"),
                "EaClip" if picker.present(first) => {
                    Some("普通格已有此网页收藏动作，切到此类型会取消勾选。")
                }
                "EaClip" => Some(first.hint),
                _ => None,
            };
            let help = if group == COMMON {
                Some(setup.unwrap_or_else(|| {
                    caption(
                        common_error
                            .unwrap_or_else(|| "直连 EaClip，无需浏览器连接器。“剪贴板”可开关历史，“打开剪贴板”会保持显示。".into()),
                    )
                }))
            } else {
                hint.map(caption)
            };
            list = list.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(group),
                    )
                    .child(grid)
                    .when_some(first.search_site(), |el, site| {
                        el.child(Self::chrome_search_sites(picker, site, cx))
                    })
                    .when_some(first.page_collection(), |el, verb| {
                        el.child(Self::chrome_collection_modes(picker, verb, cx))
                    })
                    .when_some(help, |el, info| el.child(info.min_w_0().w_full())),
            );
        }
        list
    }

    pub(crate) fn render_chrome_picker(
        &self,
        picker: &Rc<Picker>,
        stage: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let (slots, problem) = match picker.slots() {
            Ok(slots) => (slots, None),
            Err(error) => (picker.original().to_vec(), Some(error)),
        };
        let placeable = !self.recording && problem.is_none() && picker.count() > 0;
        let view = picker.stage_view(slots);
        let reason = problem.or_else(|| {
            picker
                .additions()
                .find_map(|choice| self.can_choose_chrome_action(choice).err())
        });
        let can_save = !self.recording
            && self.wheels_error.is_none()
            && reason.is_none()
            && picker.moving.is_none()
            && picker.count() > 0;
        let status = if picker.separate {
            "新轮盘的 Chrome 布局只放所选动作，需另设呼出组合。通用布局为复制、粘贴、全选和撤销。"
                .to_owned()
        } else if picker.has_layout() {
            "原动作和场景格保留。标有「场景」的位置已有专属动作。".to_owned()
        } else if picker.inheriting() {
            let inherited = picker.original();
            let scenes = inherited.iter().filter(|s| s.scene.is_some()).count();
            let common = inherited.len() - scenes;
            if picker.count() == 0 && picker.picks().contains(&true) {
                "通用格已包含所选动作。请勾选其他动作，或切回「仅用所选」。".to_owned()
            } else {
                format!("沿用通用布局的 {common} 个普通格和 {scenes} 个场景格，保存后独立编辑。")
            }
        } else {
            "保存后 Chrome 只显示所选动作。要保留原有动作，请选「沿用通用格」。".to_owned()
        };
        let verb = if picker.separate {
            "新建轮盘"
        } else if picker.has_layout() || picker.inheriting() {
            "补充动作"
        } else {
            "添加布局"
        };
        let title = if picker.separate {
            "Chrome 布局预览 · 独立新轮盘".to_owned()
        } else {
            format!("{} · Chrome 布局预览", picker.source.name)
        };
        let mut preview = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(
                div()
                    .max_w(px(stage))
                    .truncate()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        if !picker.separate {
            let target = super::ChromeTarget::from_workspace(&picker.source, self);
            preview = preview.child(caption(target.trigger_label()).max_w(px(stage)));
        }
        if view.slots.is_empty() {
            preview = preview.child(caption("在右侧勾选要放入的动作。"));
        } else {
            preview = preview.child(self.wheel_cell_stage(
                &view,
                &view_geometry(&view),
                stage,
                placeable,
                cx,
            ));
        }
        if placeable {
            let tip = if picker.moving.is_some() {
                "点空格移动，点另一新增格互换，再点原格取消。"
            } else {
                "点带「＋」的新增动作调整位置。原有格子已锁定。"
            };
            preview = preview.child(caption(tip).max_w(px(stage)));
        }
        let needs_connector = view
            .slots
            .iter()
            .any(|s| s.scene.is_none() && chrome_links::uses_connector(&s.action));
        preview = preview.child(caption(status).max_w(px(stage))).when(
            needs_connector && !self.browser_connector_ui.installed(),
            |el| el.child(caption("灰色网页动作需连接 Chrome 后使用。").max_w(px(stage))),
        );
        if picker.inheriting()
            && picker
                .original()
                .iter()
                .any(|s| chrome_links::layout_mismatch(Some(super::CHROME), &s.action).is_some())
        {
            preview = preview
                .child(caption("部分通用动作不适用于 Chrome，保存后仍保留原格。").max_w(px(stage)));
        }
        let shown = picker.clone();
        let cancel = picker.clone();
        let options = div()
            .id(SCROLL)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pr(px(6.))
            .child(self.chrome_picker_choices(picker, cx));
        let panel = div()
            .w(px(360.))
            .flex_none()
            .h_full()
            .min_h_0()
            .pl(px(22.))
            .border_l_1()
            .border_color(theme::rgb(theme::BORDER))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(30.))
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("挑选 Chrome 动作"),
                    )
                    .when(picker.has_positions() || picker.moving.is_some(), |row| {
                        let shown = picker.clone();
                        row.child(
                            small(button("chrome-auto", "恢复自动排位", Tone::Ghost, true))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reset_chrome_positions(&shown, cx)
                                })),
                        )
                    }),
            )
            .child(self.chrome_picker_modes(picker, cx))
            .child(self.smooth_scroll.wrap(SCROLL, options).with_scrollbar())
            .when_some(reason.or_else(|| self.error.clone()), |el, why| {
                el.child(
                    caption(why)
                        .text_color(theme::rgb(theme::DANGER_TEXT))
                        .w_full(),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("chrome-picker-cancel", "取消", Tone::Secondary, true).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if this.picker_shown(&cancel) {
                                    this.chrome_picker = None;
                                    this.wheel_hover = None;
                                    this.smooth_scroll.cancel(SCROLL);
                                    this.error = None;
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .child(
                        button(
                            "chrome-picker-save",
                            format!("{verb} · {} 格", picker.count()),
                            Tone::Primary,
                            can_save,
                        )
                        .flex_1()
                        .when(can_save, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.save_chrome_picker(&shown, cx)
                            }))
                        }),
                    ),
            );
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .gap(px(18.))
            .p(px(20.))
            .child(preview)
            .child(panel)
    }
}
