//! 文件菜单与剪贴板共用一次布局确认。每个场景分组必须另选，不随普通格保存。
use super::*;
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

    pub(super) fn counts(&self) -> (usize, usize) {
        self.rows
            .iter()
            .filter(|row| row.selected)
            .fold((0, 0), |(c, m), row| (c + row.clips, m + row.menus))
    }

    fn apply(&self, wheel: &mut WheelDefinition, old: &ActionSpec) -> Result<(), String> {
        self.plan.apply(wheel, old, |cell| {
            self.rows[cell.row(self.rows.len() / 2)].selected
        })
    }

    fn label(&self, index: usize) -> String {
        let layouts = self.rows.len() / 2;
        let layout = match index % layouts {
            0 => "通用",
            n => match self.plan.source.app_overrides[n - 1].process.as_str() {
                "@desktop" => "桌面",
                other => other,
            },
        };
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
    pub(super) fn history_row(
        &self,
        plan: Plan,
        index: usize,
        pending: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = plan.source.name.clone();
        let summary = format!(
            "文件菜单 {} 格、剪贴板 {} 格可改用 EaClip。先核对布局。",
            plan.menus, plan.clips
        );
        let choice = Rc::new(Choice::new(plan, pending));
        let enabled = !self.recording && self.home.trial.is_none() && self.home.job.is_none();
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
        layout::route_row(&name, summary, open)
    }

    fn reviewing_history(&self, choice: &Rc<Choice>) -> bool {
        matches!(&self.home.wheel_batch, Some(Review::History(current)) if Rc::ptr_eq(current, choice))
    }

    fn check_history(&self, choice: &Choice) -> Result<(), String> {
        let (clips, menus) = choice.counts();
        if clips + menus == 0 {
            return Err("请选择要替换的布局。".into());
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
        let stale = "方案或布局已改变，请返回重新核对。";
        if !self.reviewing_history(choice) {
            return Err(stale.into());
        }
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
        let (clips, menus) = choice.counts();
        let total = clips + menus;
        let problem = self.check_history(choice).err();
        let enabled = problem.is_none()
            && !self.recording
            && self.home.trial.is_none()
            && self.home.job.is_none();
        let draft = choice.clone();
        let save = button("history-apply", format!("原位替换 {total} 格"), Tone::Primary, enabled)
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
