//! 文件菜单与剪贴板共用一次布局确认。每个场景分组必须另选，不随普通格保存。
use super::*;
use crate::{
    wheel_editor::direction_name,
    wheel_workspace::{chrome_picker, RING_NAMES},
    wheels::WheelSlot,
};
use gpui::{point, FontWeight};

#[cfg(test)]
mod tests;

#[derive(Clone, Default)]
struct Row {
    clips: usize,
    menus: usize,
    selected: bool,
}

#[derive(Clone)]
pub(in crate::reflex_home) struct Choice {
    plan: Rc<Plan>,
    pending: Option<u64>,
    rows: Vec<Row>,
    chrome: Rc<[WheelSlot]>,
    chrome_trigger: Option<Rc<settings::Binding>>,
    add_chrome: bool,
}

impl Choice {
    pub(super) fn new(plan: Plan, pending: Option<u64>) -> Self {
        let layouts = 1 + plan.source.app_overrides.len();
        // 前半是通用、各应用的普通格，后半为对应的场景格。
        let mut rows = vec![Row::default(); 2 * layouts];
        for cell in &plan.cells {
            let row = &mut rows[cell.row(layouts)];
            if cell.verb == Verb::ClipToggle {
                row.clips += 1;
            } else {
                row.menus += 1;
            }
        }
        for row in &mut rows[..layouts] {
            row.selected = row.clips > 0 && row.menus > 0;
        }
        Self {
            chrome: chrome_picker::history_additions(&plan.source).into(),
            chrome_trigger: None,
            add_chrome: false,
            plan: Rc::new(plan),
            pending,
            rows,
        }
    }

    pub(super) fn toggle(&mut self, index: usize) {
        if let Some(row) = self.rows.get_mut(index) {
            row.selected = !row.selected;
        }
    }

    fn replacements(&self) -> (usize, usize) {
        self.rows
            .iter()
            .filter(|row| row.selected)
            .fold((0, 0), |(c, m), row| (c + row.clips, m + row.menus))
    }

    fn additions(&self) -> &[WheelSlot] {
        if self.add_chrome {
            &self.chrome
        } else {
            &[]
        }
    }

    pub(super) fn counts(&self) -> (usize, usize) {
        let (mut clips, mut menus) = self.replacements();
        for slot in self.additions() {
            if slot.action == direct(Verb::ClipToggle) {
                clips += 1;
            } else {
                menus += 1;
            }
        }
        (clips, menus)
    }

    fn save_label(&self) -> String {
        let (clips, menus) = self.replacements();
        match (clips + menus, self.additions().len()) {
            (n, 0) => format!("原位替换 {n} 格"),
            (0, n) => format!("在 Chrome 新增 {n} 格"),
            (n, m) => format!("替换 {n} 格，新增 {m} 格"),
        }
    }

    fn chrome_preview(&self) -> String {
        self.chrome
            .iter()
            .filter_map(|slot| {
                let p = slot.position?;
                let ring = RING_NAMES[usize::from(p.ring)];
                let direction = direction_name(p.sector, (p.sectors, p.half_step));
                Some(format!("{}在{ring}{direction}", slot.label))
            })
            .collect::<Vec<_>>()
            .join("，")
    }

    fn apply(&self, wheel: &mut WheelDefinition, old: &ActionSpec) -> Result<(), String> {
        let replace = |cell: &Cell| self.rows[cell.row(self.rows.len() / 2)].selected;
        if self.additions().is_empty() {
            return self.plan.apply(wheel, old, replace);
        }
        self.plan.verify(wheel, old)?;
        if chrome_picker::history_additions(wheel) != self.additions() {
            return Err("Chrome 布局空位已变化，请重新核对。".into());
        }
        // 先在副本上完成替换和补位，任一检查失败都不交付局部改动。
        let mut next = wheel.clone();
        if self.replacements() != (0, 0) {
            self.plan.apply(&mut next, old, replace)?;
        }
        let app = next
            .app_overrides
            .iter_mut()
            .find(|app| app.process.eq_ignore_ascii_case("chrome.exe"))
            .ok_or("找不到已有的 Chrome 布局。")?;
        app.slots.extend_from_slice(self.additions());
        next.validate()?;
        *wheel = next;
        Ok(())
    }

    fn layout_name(&self, index: usize) -> &str {
        match index {
            0 => "通用",
            n => match self.plan.source.app_overrides[n - 1].process.as_str() {
                "@desktop" => "桌面",
                other => other,
            },
        }
    }

    // 首页列表会重排，不能让新的轮盘或重新加载后的布局沿用上次按下的按钮。
    fn pair_button_id(&self, generation: u64) -> gpui::SharedString {
        format!("history-pairs-{generation}-{}", self.plan.source.id).into()
    }

    // 首页只确认能完整列清范围的普通布局。多个同名格、场景或额外补位留在详细核对页。
    fn paired_layouts(&self) -> Option<String> {
        if self.pending.is_some() || self.add_chrome {
            return None;
        }
        let mut names = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let paired = index < self.rows.len() / 2 && row.menus > 0 && row.clips > 0;
            if row.selected != paired {
                return None;
            }
            if paired {
                // 候选只包含受支持的旧动作，同名的自定义动作也会使首页说明产生歧义。
                let slots = match index {
                    0 => &self.plan.source.slots,
                    n => &self.plan.source.app_overrides[n - 1].slots,
                };
                let count = |label: &str| {
                    slots
                        .iter()
                        .filter(|slot| slot.scene.is_none() && slot.label.trim() == label)
                        .count()
                };
                if count("文件菜单") != 1 || count("剪贴板") != 1 {
                    return None;
                }
                let name = self.layout_name(index);
                if name.contains('、') || name.chars().any(char::is_control) {
                    return None;
                }
                names.push(name);
            }
        }
        let names = names.join("、");
        (!names.is_empty() && names.chars().count() <= 64).then_some(names)
    }

    fn label(&self, index: usize) -> String {
        let layouts = self.rows.len() / 2;
        let layout = self.layout_name(index % layouts);
        let scene = if index >= layouts {
            " · 场景格"
        } else {
            ""
        };
        let row = &self.rows[index];
        let prefix = if row.selected { "✓ " } else { "" };
        let kinds = match (row.clips, row.menus) {
            (0, menus) => format!("文件菜单 {menus}"),
            (clips, 0) => format!("剪贴板 {clips}"),
            (clips, menus) => format!("文件菜单 {menus} · 剪贴板 {clips}"),
        };
        format!("{prefix}{layout}{scene}　{kinds}")
    }
}

impl Cell {
    fn row(&self, layouts: usize) -> usize {
        self.layout + if self.scene { layouts } else { 0 }
    }
}

impl Workspace {
    fn history_choice(&self, plan: Plan, pending: Option<u64>) -> Choice {
        let mut choice = Choice::new(plan, pending);
        if !choice.chrome.is_empty() {
            choice.chrome_trigger = chrome_picker::history_trigger(
                self.triggers.bindings(),
                self.excluded_applications.saved(),
                &choice.plan.source.id,
            )
            .cloned()
            .map(Rc::new);
        }
        choice
    }

    pub(super) fn history_row(
        &self,
        plan: Plan,
        index: usize,
        pending: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = plan.source.name.clone();
        let mut summary = format!(
            "文件菜单 {} 格、剪贴板 {} 格可改用 EaClip。",
            plan.menus, plan.clips
        );
        let choice = self.history_choice(plan, pending);
        if choice.chrome_trigger.is_some() {
            summary.push_str("还可补到 Chrome 空位。");
        }
        let choice = Rc::new(choice);
        let enabled = !self.recording && self.home.trial.is_none() && self.home.job.is_none();
        let draft = choice.clone();
        let open = small(button(
            ("history-routes", index),
            "选择直连布局…",
            Tone::Secondary,
            enabled,
        ))
        .when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if this.home.wheel_batch.is_none()
                    && !this.test_data
                    && !this.recording
                    && this.home.trial.is_none()
                    && this.home.job.is_none()
                    && this.home.draft.as_ref().map(|p| p.ids.as_slice())
                        == choice.pending.as_ref().map(std::slice::from_ref)
                {
                    this.home.wheel_batch = Some(Review::History(choice.clone()));
                    this.home.notice = None;
                    this.home.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
            }))
        });
        let Some(names) = draft.paired_layouts() else {
            return layout::route_row(&name, summary, open);
        };
        let (clips, menus) = draft.replacements();
        let enabled = self.home_idle() && self.check_history(&draft).is_ok();
        let generation = self.wheel_generation;
        let save = small(button(
            draft.pair_button_id(generation),
            draft.save_label(),
            Tone::Primary,
            enabled,
        )).when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if this.wheel_generation != generation {
                    return;
                }
                this.home.notice = Some(match this.save_home_pairs(&draft, cx) {
                    Ok(()) => format!("已直连 EaClip，文件菜单 {menus} 格、剪贴板 {clips} 格。其他格子和快捷键未变。"),
                    Err(reason) => reason,
                });
                cx.notify();
            }))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(save.flex_none())
                    .child(open.flex_none())
                    .child(
                        detail_line(
                            format!(
                                "「{name}」文件菜单 {menus} 格、剪贴板 {clips} 格改用日常 EaClip"
                            ),
                            theme::TEXT,
                        )
                        .min_w_0()
                        .flex_1(),
                    ),
            )
            .child(detail_line(
                format!("仅替换 {names} 的普通格。不沿用旧数据目录参数，文件菜单会附带选中路径。"),
                theme::TEXT_SOFT,
            ))
    }

    fn reviewing_history(&self, choice: &Rc<Choice>) -> bool {
        matches!(&self.home.wheel_batch, Some(Review::History(current)) if Rc::ptr_eq(current, choice))
    }

    fn check_history(&self, choice: &Choice) -> Result<(), String> {
        let (clips, menus) = choice.counts();
        if clips + menus == 0 {
            return Err("请至少选择一项改动。".into());
        }
        if choice.add_chrome {
            let live = chrome_picker::history_trigger(
                self.triggers.bindings(),
                self.excluded_applications.saved(),
                &choice.plan.source.id,
            );
            if live.is_none() || live != choice.chrome_trigger.as_deref() {
                return Err("Chrome 呼出组合已变化或已停用，请返回重新核对。".into());
            }
        }
        for (count, verb) in [(clips, Verb::ClipToggle), (menus, Verb::FileMenu)] {
            if count > 0 {
                self.eaclip_verb(&PluginActionRef::eaclip(verb))?;
            }
        }
        Ok(())
    }

    pub(super) fn save_direct_wheel(
        &mut self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.reviewing_history(choice) {
            return Err("方案或布局已改变，请返回重新核对。".into());
        }
        self.apply_history(choice, cx)
    }

    pub(super) fn save_home_pairs(
        &mut self,
        choice: &Choice,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.home_idle() || choice.paired_layouts().is_none() {
            return Err("请返回「我的操作」核对轮盘布局。".into());
        }
        self.apply_history(choice, cx)
    }

    fn apply_history(&mut self, choice: &Choice, cx: &mut Context<Self>) -> Result<(), String> {
        let stale = "方案或布局已改变，请返回重新核对。";
        let plan = &choice.plan;
        let old = match (&self.home.draft, choice.pending) {
            (Some(preview), Some(id)) if preview.ids.as_slice() == [id] => {
                preview.verify(self.triggers.bindings())?;
                self.original_clip(preview).ok_or(stale)?
            }
            (None, None)
                if self.remaining_history(&plan.source).as_ref() == Some(plan.as_ref()) =>
            {
                &plan.original
            }
            _ => return Err(stale.into()),
        };
        self.check_history(choice)?;
        let mut next = self.wheels.clone();
        let wheel = next
            .wheels
            .iter_mut()
            .find(|w| w.id == plan.source.id)
            .ok_or(stale)?;
        choice.apply(wheel, old)?;
        self.commit_direct_wheels(next, cx)?;
        self.home.wheel_batch = None;
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        Ok(())
    }

    pub(in crate::reflex_home) fn history_review(
        &self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut layouts = div().flex().flex_wrap().gap(px(8.));
        for (i, row) in choice.rows.iter().enumerate() {
            if row.clips + row.menus == 0 {
                continue;
            }
            let draft = choice.clone();
            let tone = if row.selected {
                Tone::Secondary
            } else {
                Tone::Ghost
            };
            layouts = layouts.child(
                small(button(("history-layout", i), choice.label(i), tone, true)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Some(Review::History(current)) = &mut this.home.wheel_batch {
                            if Rc::ptr_eq(current, &draft) {
                                Rc::make_mut(current).toggle(i);
                                this.home.notice = None;
                                cx.notify();
                            }
                        }
                    }),
                ),
            );
        }
        let chrome = choice.chrome_trigger.as_ref().map(|binding| {
            let draft = choice.clone();
            let mut hint = format!("{}。", choice.chrome_preview());
            if choice
                .chrome
                .iter()
                .any(|slot| slot.action == direct(Verb::FileMenu))
            {
                hint.push_str("在 Chrome 打开普通文件菜单，不附加资源管理器选区。");
            }
            if !binding.spec.pointer_scope.is_global() || !binding.spec.conditions.is_empty() {
                hint.push_str("呼出组合另有触发条件。");
            }
            let toggle = theme::switch("history-chrome", choice.add_chrome).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(Review::History(current)) = &mut this.home.wheel_batch {
                        if Rc::ptr_eq(current, &draft) {
                            Rc::make_mut(current).add_chrome = !draft.add_chrome;
                            this.home.notice = None;
                            cx.notify();
                        }
                    }
                },
            ));
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(toggle)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .flex_1()
                        .gap(px(4.))
                        .child(format!(
                            "补到 Chrome 空位 · 新增 {} 格",
                            choice.chrome.len()
                        ))
                        .child(detail_line(hint, theme::TEXT_SOFT)),
                )
        });
        let (clips, menus) = choice.counts();
        let problem = self.check_history(choice).err();
        let enabled = problem.is_none()
            && !self.recording
            && self.home.trial.is_none()
            && self.home.job.is_none();
        let draft = choice.clone();
        let save = button("history-apply", choice.save_label(), Tone::Primary, enabled)
            .when(enabled, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    if !this.reviewing_history(&draft) {
                        return;
                    }
                    this.home.notice = Some(match this.save_direct_wheel(&draft, cx) {
                        Ok(()) => format!("已直连 EaClip，文件菜单 {menus} 格、剪贴板 {clips} 格。其他格子和快捷键未变。"),
                        Err(reason) => reason,
                    });
                    cx.notify();
                }))
            });
        let draft = choice.clone();
        let back = button("history-back", "返回", Tone::Ghost, true).on_click(cx.listener(
            move |this, _, _, cx| {
                if this.reviewing_history(&draft) {
                    this.home.wheel_batch = None;
                    this.home.notice = None;
                    cx.notify();
                }
            },
        ));
        let title = format!("「{}」文件菜单与剪贴板", choice.plan.source.name);
        let scope = "默认勾选两种动作都有的普通布局。只有一种动作的布局和场景格需要另选。";
        let notice = "改用日常 EaClip，不沿用旧数据目录参数。文件菜单会附带资源管理器或 Windows 原生桌面上的选中路径。";
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(18.))
            .bg(theme::rgb(theme::ROW))
            .rounded(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(detail_line(scope, theme::TEXT_SOFT))
            .child(layouts)
            .children(chrome)
            .child(format!("已选文件菜单 {menus} 格、剪贴板 {clips} 格"))
            .child(detail_line(notice, theme::TEXT_SOFT))
            .children(self.inline_eaclip_setup(cx))
            .when_some(problem, |el, reason| {
                el.child(detail_line(reason, theme::RECORD))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(back)
                    .child(div().flex_1())
                    .child(save),
            )
    }
}
