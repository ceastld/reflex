use super::{
    super::{detail_line, layout},
    direct, history_additions, Choice, Context, Group, Preview, Rc, Verb, WheelDefinition,
    WheelSlot, Workspace,
};
use crate::{
    button, small, theme,
    wheel_editor::direction_name,
    wheel_workspace::{chrome_links, RING_NAMES},
    Tone,
};
use gpui::{div, prelude::*, px, Div, FontWeight};

fn position(slot: &WheelSlot, index: usize) -> String {
    match slot.position {
        Some(p) => format!(
            "{}{} · {}/{}",
            RING_NAMES[p.ring as usize],
            direction_name(p.sector, (p.sectors, p.half_step)),
            p.sector + 1,
            p.sectors
        ),
        None => format!("第 {} 格", index + 1),
    }
}

impl Preview {
    fn label(&self) -> String {
        match (self.replacements, self.added) {
            (0, 0) => "保存 Chrome 布局".into(),
            (0, n) => format!("新增 {n} 格"),
            (n, 0) => format!("原位替换 {n} 格"),
            (n, m) => format!("替换 {n} 格，新增 {m} 格"),
        }
    }
}

impl Choice {
    fn chrome_row(&self, index: usize) -> (String, String) {
        let item = &self.items[index];
        let slot = &self.source.app_overrides[self.layout].slots[item.index];
        let hint = match item.group {
            Group::Browser if item.action == chrome_links::BLANK.action() => {
                "用浏览器连接器打开空白标签页。".into()
            }
            Group::Browser => "用浏览器连接器复制当前网页信息，会覆盖剪贴板。".into(),
            Group::Page => "在 Reflex 核对标题、地址和文件夹后，将链接保存到 EaClip。".into(),
            Group::Search => format!("把选中文字发送到 {} 搜索。", self.site.host()),
            Group::Copy => "EaClip 发送 Ctrl+C，会覆盖剪贴板。在 EaClip 确认后保存草稿。".into(),
            Group::Settings => {
                "改作文件菜单，旧设置入口将被替换。在 Chrome 中不附加文件选区。".into()
            }
            Group::EditWheel => {
                "保留已有的文件菜单。选用后，原设置格会打开 Chrome 轮盘编辑页，不再显示旧设置列表。"
                    .into()
            }
        };
        let name = match item.group.replacement_label() {
            Some(label) => format!("{} → {label}", slot.label),
            None => slot.label.clone(),
        };
        (format!("{name}　{}", position(slot, item.index)), hint)
    }
}

impl Workspace {
    pub(in crate::reflex_home::direct) fn chrome_review_entry(
        &self,
        wheel: &WheelDefinition,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let choice = Rc::new(self.chrome_choice(wheel)?);
        let changes = choice.items.len();
        let available = history_additions(wheel);
        let summary = match (changes, available.len()) {
            (1, 0) if choice.items[0].group == Group::EditWheel => {
                "可将 Chrome 的「设置菜单」改为「编辑轮盘」，保留已有的文件菜单。".into()
            }
            (0, _) => format!(
                "可补入{}。",
                available
                    .iter()
                    .map(|s| s.label.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            ),
            (n, 0) => format!("可逐格核对 {n} 个旧动作，保留位置和呼出组合。"),
            (n, m) => format!("可核对 {n} 个旧动作，另有 {m} 个 EaClip 入口可补到空位。"),
        };
        let enabled = self.home_idle();
        let open = small(button(
            ("chrome-review", index),
            "Chrome 直连…",
            Tone::Secondary,
            enabled,
        ))
        .when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.open_chrome_review(choice.clone(), cx);
            }))
        });
        Some(layout::route_row(&wheel.name, summary, open))
    }

    pub(in crate::reflex_home) fn chrome_review(
        &self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Div {
        let preview = choice.preview();
        let slots = &choice.source.app_overrides[choice.layout].slots;
        let mut body = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .bg(theme::rgb(theme::ROW))
            .rounded(px(12.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("「{}」Chrome 直连", choice.source.name)),
            )
            .child(detail_line(
                "只改 Chrome 普通格。关闭开关可保留原动作，其他布局、场景格和呼出组合不变。",
                theme::TEXT_SOFT,
            ));
        if !choice.trigger.spec.pointer_scope.is_global()
            || !choice.trigger.spec.conditions.is_empty()
        {
            body = body.child(detail_line("现有呼出组合另有触发条件。", theme::TEXT_SOFT));
        }
        if !preview.available.is_empty() {
            let draft = choice.clone();
            let toggle = theme::switch("chrome-fill-history", choice.add_history).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.edit_chrome_review(&draft, |d| d.add_history = !d.add_history, cx)
                }),
            );
            let names = preview
                .available
                .iter()
                .enumerate()
                .map(|(index, slot)| {
                    format!("{}在{}", slot.label, position(slot, slots.len() + index))
                })
                .collect::<Vec<_>>()
                .join("，");
            let hint = if preview
                .available
                .iter()
                .any(|s| s.action == direct(Verb::FileMenu))
            {
                "使用日常 EaClip，文件菜单不附加资源管理器选区。"
            } else {
                "打开或收起日常 EaClip 的剪贴板历史。"
            };
            body = body.child(row(
                toggle,
                format!("补到空位　{names}"),
                hint.to_owned(),
                false,
            ));
        }
        let mut search = false;
        for (index, item) in choice.items.iter().enumerate() {
            let draft = choice.clone();
            let on = choice.selected[index];
            let toggle = theme::switch(("chrome-replace", item.index), on).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.edit_chrome_review(&draft, |d| d.selected[index] = !on, cx)
                },
            ));
            let (title, hint) = choice.chrome_row(index);
            body = body.child(row(
                toggle,
                title,
                hint,
                on && matches!(item.group, Group::Settings | Group::EditWheel | Group::Copy),
            ));
            if item.group == Group::Search && on && !search {
                search = true;
                let draft = choice.clone();
                body = body.child(Self::search_site_tabs(
                    "chrome-direct-site",
                    Some(choice.site),
                    cx,
                    move |this, site, cx| this.edit_chrome_review(&draft, |d| d.site = site, cx),
                ));
            }
        }
        if !preview.available.is_empty()
            || choice
                .items
                .iter()
                .any(|c| matches!(c.group, Group::Page | Group::Copy | Group::Settings))
        {
            body = body.children(self.inline_eaclip_setup(cx));
        }
        if choice
            .items
            .iter()
            .any(|c| matches!(c.group, Group::Browser | Group::Page))
        {
            body = body.children(self.inline_browser_setup(cx));
        }
        let problem = choice
            .check(&preview, |a| self.action_unavailable_reason(a))
            .and_then(|()| self.check_edited_layout(&choice.source, &preview.wheel))
            .err();
        let ready = problem.is_none()
            && !self.recording
            && self.home.trial.is_none()
            && self.home.job.is_none();
        let back = choice.clone();
        let draft = choice.clone();
        let message = format!(
            "「{}」Chrome 已替换 {} 格，新增 {} 格。其他布局和呼出组合未变。",
            choice.source.name, preview.replacements, preview.added
        );
        let save =
            button("chrome-review-save", preview.label(), Tone::Primary, ready).when(ready, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    if !this.showing_chrome(&draft) {
                        return;
                    }
                    this.home.notice = Some(match this.save_chrome_review(&draft, cx) {
                        Ok(()) => message.clone(),
                        Err(error) => error,
                    });
                    cx.notify();
                }))
            });
        body.when(self.home.wheel_undo.is_some(), |el| {
            el.child(detail_line(
                "保存后，之前的轮盘撤销记录将失效。",
                theme::TEXT_SOFT,
            ))
        })
        .when_some(problem, |el, error| {
            el.child(detail_line(error, theme::RECORD))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    button("chrome-review-back", "返回", Tone::Ghost, true).on_click(
                        cx.listener(move |this, _, _, cx| this.close_chrome_review(&back, cx)),
                    ),
                )
                .child(
                    detail_line(
                        format!("保存后保留 {} 格已识别的旧调用", preview.remaining),
                        theme::TEXT_SOFT,
                    )
                    .min_w_0()
                    .flex_1(),
                )
                .child(save),
        )
    }
}

fn row(toggle: impl IntoElement, title: String, hint: String, warning: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(toggle)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(title)
                .child(detail_line(
                    hint,
                    if warning {
                        theme::RECORD
                    } else {
                        theme::TEXT_SOFT
                    },
                )),
        )
}
