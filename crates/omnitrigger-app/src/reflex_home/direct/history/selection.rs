//! 普通格和场景格分行，同一行的两种动作各自确认。
use super::*;

impl Workspace {
    pub(super) fn edit_history_choice(
        &mut self,
        draft: &Rc<Choice>,
        edit: impl FnOnce(&mut Choice),
        cx: &mut Context<Self>,
    ) {
        let Some(Review::History(current)) = &mut self.home.wheel_batch else {
            return;
        };
        if Rc::ptr_eq(current, draft) {
            edit(Rc::make_mut(current));
            self.home.notice = None;
            cx.notify();
        }
    }

    pub(super) fn history_selection(&self, choice: &Rc<Choice>, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap(px(7.));
        let ordinary = &choice.rows[..choice.rows.len() / 2];
        if ordinary.iter().any(Row::paired) {
            let mut quick = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(detail_line("重选同时有两项的普通布局", theme::TEXT_SOFT));
            for (i, (label, only)) in [
                ("两项", None),
                ("仅文件菜单", Some(Verb::FileMenu)),
                ("仅剪贴板", Some(Verb::ClipToggle)),
            ]
            .into_iter()
            .enumerate()
            {
                let draft = choice.clone();
                quick = quick.child(
                    small(button(("history-pick", i), label, Tone::Secondary, true)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.edit_history_choice(&draft, |c| c.choose_pairs(only), cx)
                        }),
                    ),
                );
            }
            list = list.child(quick);
        }
        for (i, row) in choice.rows.iter().enumerate() {
            if row.clips + row.menus == 0 {
                continue;
            }
            let mut line = div().flex().flex_wrap().items_center().gap(px(8.)).child(
                detail_line(choice.label(i), theme::TEXT)
                    .flex_1()
                    .min_w(px(110.)),
            );
            for (verb, label, count, id) in [
                (Verb::FileMenu, "文件菜单", row.menus, "history-menu"),
                (Verb::ClipToggle, "剪贴板", row.clips, "history-clip"),
            ] {
                if count == 0 {
                    line = line.child(
                        div()
                            .w(px(134.))
                            .text_center()
                            .child(detail_line("—", theme::TEXT_FAINT)),
                    );
                    continue;
                }
                let on = row.includes(verb);
                let draft = choice.clone();
                let text = format!("{}{label} {count} 格", if on { "✓ " } else { "" });
                let tone = if on { Tone::Secondary } else { Tone::Ghost };
                line = line.child(
                    small(button((id, i), text, tone, true))
                        .w(px(134.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_history_choice(&draft, |c| c.rows[i].toggle(verb), cx)
                        })),
                );
            }
            list = list.child(line);
        }
        if let Some(binding) = &choice.chrome_trigger {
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
            let mut extra = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(detail_line("补到 Chrome 空位", theme::TEXT).flex_1());
            for (i, slot) in choice.chrome.iter().enumerate() {
                let draft = choice.clone();
                let on = choice.add_chrome[i];
                let text = format!("{}新增{}", if on { "✓ " } else { "" }, slot.label);
                let tone = if on { Tone::Secondary } else { Tone::Ghost };
                extra = extra.child(
                    small(button(("history-add", i), text, tone, true))
                        .w(px(134.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_history_choice(&draft, |c| c.add_chrome[i] = !on, cx)
                        })),
                );
            }
            list = list.child(extra).child(detail_line(hint, theme::TEXT_SOFT));
        }
        list
    }
}
