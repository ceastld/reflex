//! 只在确认时修改当前轮盘。未保存的快捷键方案由原流程负责。
use super::super::Review;
use super::{ActionSpec, Batch, Kind, Rc, Verb, WheelDefinition};
use crate::{
    button, reflex_home::detail_line, small, theme, wheel_workspace::chrome_links, Tone, Workspace,
};
use gpui::{div, point, prelude::*, px, Context, Div, FontWeight};

impl Workspace {
    pub(in crate::reflex_home::direct) fn wheel_batch_entry(
        &self,
        wheel: &WheelDefinition,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let batch = Rc::new(Batch::new(wheel)?);
        let actions = Kind::ALL
            .into_iter()
            .filter(|kind| batch.cells.iter().any(|c| c.kind == *kind))
            .map(Kind::label)
            .collect::<Vec<_>>()
            .join("、");
        let enabled = self.home.trial.is_none() && !self.recording;
        let open = small(button(
            ("common-entry", index),
            "选择布局…",
            Tone::Secondary,
            enabled,
        ))
        .when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.open_common_batch(&batch, cx);
            }))
        });
        Some(super::super::layout::route_row(&wheel.name, actions, open))
    }

    pub(super) fn open_common_batch(&mut self, batch: &Rc<Batch>, cx: &mut Context<Self>) {
        if self.home.wheel_batch.is_some()
            || self.home.trial.is_some()
            || self.recording
            || self.test_data
            || !self.uses_wheel(&batch.source)
            || !self.wheels.wheels.contains(&batch.source)
        {
            return;
        }
        self.home.wheel_batch = Some(Review::Common(batch.clone()));
        self.home.notice = None;
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn showing_common_batch(&self, expected: &Rc<Batch>) -> bool {
        matches!(&self.home.wheel_batch, Some(Review::Common(current)) if Rc::ptr_eq(current, expected))
    }

    pub(super) fn close_common_batch(&mut self, expected: &Rc<Batch>, cx: &mut Context<Self>) {
        if self.showing_common_batch(expected) {
            self.home.wheel_batch = None;
            self.home.notice = None;
            cx.notify();
        }
    }

    pub(super) fn update_batch(
        &mut self,
        expected: &Rc<Batch>,
        update: impl FnOnce(&mut Batch),
        cx: &mut Context<Self>,
    ) {
        if let Some(Review::Common(current)) = &mut self.home.wheel_batch {
            if Rc::ptr_eq(current, expected) {
                update(Rc::make_mut(current));
                self.home.notice = None;
                cx.notify();
            }
        }
    }

    pub(super) fn save_wheel_batch(
        &mut self,
        batch: &Rc<Batch>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.showing_common_batch(batch) {
            return Err("选择已变化，请重新核对。".into());
        }
        let mut next = self.wheels.clone();
        let wheel = next
            .wheels
            .iter_mut()
            .find(|w| w.id == batch.source.id && self.uses_wheel(w))
            .ok_or("当前轮盘或呼出组合已变化，请重新核对。")?;
        batch.apply(wheel, |action| self.action_unavailable_reason(action))?;
        self.commit_direct_wheels(next, cx)?;
        self.home.wheel_batch = None;
        self.home.scroll.set_offset(point(px(0.), px(0.)));
        Ok(())
    }

    pub(in crate::reflex_home) fn wheel_batch_review(
        &self,
        batch: &Rc<Batch>,
        cx: &mut Context<Self>,
    ) -> Div {
        let counts = batch.counts();
        let total: usize = counts.iter().sum();
        let mut layout_bar = div().flex().flex_wrap().gap(px(6.));
        for (index, &selected) in batch.layouts.iter().enumerate() {
            if !batch.cells.iter().any(|c| c.layout == index) {
                continue;
            }
            let name = match index {
                0 => "通用",
                i => match batch.source.app_overrides[i - 1].process.as_str() {
                    "@desktop" => "桌面",
                    process => process,
                },
            };
            let n = batch
                .cells
                .iter()
                .filter(|c| c.layout == index && batch.kinds[c.kind as usize])
                .count();
            let has_link = batch
                .cells
                .iter()
                .any(|c| c.layout == index && c.kind == Kind::SaveSelectedLink);
            let link = if has_link { " · 有网页收藏" } else { "" };
            let label = format!(
                "{}{}{link} · {n} 格",
                if selected { "✓ " } else { "" },
                name
            );
            let draft = batch.clone();
            let chip = small(button(
                ("common-layout", index),
                label,
                if selected {
                    Tone::Secondary
                } else {
                    Tone::Ghost
                },
                true,
            ))
            .max_w(px(275.))
            .overflow_hidden()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.update_batch(&draft, |d| d.toggle_layout(index), cx)
            }));
            layout_bar = layout_bar.child(chip);
        }
        let mut actions = div().flex().flex_col().gap(px(8.));
        for kind in Kind::ALL {
            let index = kind as usize;
            if !batch.cells.iter().any(|c| c.kind == kind) {
                continue;
            }
            let draft = batch.clone();
            let selected = batch.kinds[index];
            let action = kind.action(batch.site);
            let hint = match &action {
                ActionSpec::Selection(s) => s.description(),
                _ if kind == Kind::CollectCopy => chrome_links::COLLECT_COPY_HINT.to_owned(),
                _ if kind == Kind::SaveSelectedLink => format!(
                    "保留原格名和方位，跳过 Chrome 专属布局。{}",
                    chrome_links::eaclip_hint(Verb::SaveSelectedLink).unwrap_or_default()
                ),
                _ => format!("EaClip · {}", chrome_links::BOOKMARK_HINT),
            };
            let color = if selected && matches!(kind, Kind::CollectCopy | Kind::SaveSelectedLink) {
                theme::RECORD
            } else {
                theme::TEXT_SOFT
            };
            let label = if selected {
                format!("{} · {} 格", kind.label(), counts[index])
            } else {
                let available = batch
                    .cells
                    .iter()
                    .filter(|c| c.kind == kind && batch.layouts[c.layout])
                    .count();
                format!("{} · 保留原有 {available} 格", kind.label())
            };
            let toggle = theme::switch(("common-kind", index), selected).on_click(cx.listener(
                move |this, _, _, cx| this.update_batch(&draft, |d| d.toggle_kind(kind), cx),
            ));
            actions = actions.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(toggle)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label)
                            .child(detail_line(hint, color)),
                    ),
            );
            if selected && kind == Kind::Search {
                let draft = batch.clone();
                actions = actions.child(Self::search_site_tabs(
                    "common-site",
                    Some(batch.site),
                    cx,
                    move |this, site, cx| this.update_batch(&draft, |d| d.site = site, cx),
                ));
            }
        }
        let bookmarks = counts[Kind::Bookmarks as usize] > 0;
        if bookmarks
            || counts[Kind::CollectCopy as usize] > 0
            || counts[Kind::SaveSelectedLink as usize] > 0
        {
            actions = actions.children(self.inline_eaclip_setup(cx));
        }
        // 书签连接由 EaClip 自行发现。提供连接器安装入口，保存时沿用插件的可用性判定。
        if bookmarks {
            actions = actions.children(self.inline_browser_setup(cx));
        }
        let problem = batch
            .check(|action| self.action_unavailable_reason(action))
            .err();
        let enabled = problem.is_none() && !self.recording && self.home.trial.is_none();
        let back = batch.clone();
        let draft = batch.clone();
        let save = button(
            "common-apply",
            format!("原位替换 {total} 格"),
            Tone::Primary,
            enabled,
        )
        .when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if !this.showing_common_batch(&draft) {
                    return;
                }
                this.home.notice = Some(match this.save_wheel_batch(&draft, cx) {
                    Ok(()) => format!(
                        "「{}」已替换 {total} 格。呼出组合和其他格子保持不变。",
                        draft.source.name
                    ),
                    Err(reason) => reason,
                });
                cx.notify();
            }))
        });
        div().flex_none().flex().flex_col().gap(px(14.)).p(px(18.)).bg(theme::rgb(theme::ROW)).rounded(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("「{}」选区与书签",batch.source.name)))
            .child(detail_line("只替换所选布局的普通格，保留原位置和场景格。搜索选中和打开网页直接读取选区，不模拟复制。",theme::TEXT_SOFT))
            .child(layout_bar)
            .child(actions)
            .when_some(problem,|el,reason|el.child(detail_line(reason,theme::RECORD)))
            .child(div().flex().items_center().gap(px(8.))
                .child(button("common-back","返回",Tone::Ghost,true)
                    .on_click(cx.listener(move |this,_,_,cx| this.close_common_batch(&back, cx))))
                .child(div().flex_1()).child(save))
    }
}
