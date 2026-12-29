use super::*;
use crate::{button, caption, settings, small, theme, Tone};
use gpui::{div, Div};

impl Summary {
    fn counts(&self) -> String {
        let n = self.replacements.values().sum::<usize>();
        let mut text = format!(
            "可直连 {n} 格，阻止 {} 格，已停用 {} 格",
            self.blocked, self.already_disabled
        );
        if n > 0 {
            text.push('。');
            text.push_str(
                &self
                    .replacements
                    .iter()
                    .map(|(name, n)| format!("{name} {n}"))
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
        }
        text
    }
}

impl Workspace {
    fn wheel_policy_available(&self) -> bool {
        !self.test_data
            && self.plugin_settings_error.is_none()
            && !self.recording
            && !self.eaclip_busy
            && self.wheels_error.is_none()
            && !self.legacy_close_requested
            && self.home.wheel_trial.is_none()
    }

    fn wheel_policy_summary(&self) -> Summary {
        Summary::new(
            self.plugins.wheel_quicker_disabled(),
            &self.wheels,
            self.triggers.bindings(),
            self.excluded_applications.saved(),
        )
    }

    #[cfg(test)]
    pub(crate) fn check_wheel_policy_ui(&mut self, cx: &mut Context<Self>) {
        let before = self.wheels.clone();
        let bindings = self.triggers.bindings().to_vec();
        let draft = self.pending.clone();
        assert!(self.wheel_policy_available());
        assert!(!self.wheel_quicker_disabled());
        let shown = self.wheel_policy_summary();
        self.confirm_wheel_policy(&shown, cx);
        assert!(!self.wheel_quicker_disabled());
        let mut stale = shown.clone();
        stale.blocked += 1;
        self.wheel_policy_review = Some(stale.clone());
        self.confirm_wheel_policy(&stale, cx);
        assert_eq!(self.wheel_policy_review.as_ref(), Some(&shown));
        assert!(!self.wheel_quicker_disabled());
        for expected in [true, false] {
            let shown = self.wheel_policy_summary();
            self.wheel_policy_review = Some(shown.clone());
            self.confirm_wheel_policy(&shown, cx);
            assert!(self.wheel_policy_review.is_none(), "{:?}", self.error);
            assert_eq!(self.wheel_quicker_disabled(), expected);
            assert_eq!(
                crate::plugins::Plugins::load(&settings::path())
                    .unwrap()
                    .wheel_quicker_disabled(),
                expected
            );
            assert_eq!(self.wheels, before);
            assert_eq!(self.triggers.bindings(), bindings.as_slice());
            assert_eq!(self.pending, draft);
        }
    }

    fn confirm_wheel_policy(&mut self, shown: &Summary, cx: &mut Context<Self>) {
        if !self.wheel_policy_available() || self.wheel_policy_review.as_ref() != Some(shown) {
            return;
        }
        let current = self.wheel_policy_summary();
        if current != *shown {
            self.wheel_policy_review = Some(current);
            self.eaclip_status = Some("轮盘配置已变化，请重新核对。".into());
            cx.notify();
            return;
        }
        let disabled = !shown.disabled;
        let next = self
            .plugins
            .set_wheel_quicker_disabled(&settings::path(), disabled)
            .map_err(|e| e.to_string());
        if self.apply_plugin_settings(next, "轮盘本机直连", disabled, cx) {
            self.eaclip_status = Some(
                if disabled {
                    "已停用轮盘里的 Quicker 调用，原格保留。"
                } else {
                    "已恢复按保存的轮盘格执行。"
                }
                .into(),
            );
        }
    }

    pub(crate) fn wheel_policy_control(&self, cx: &mut Context<Self>) -> Div {
        let editable = self.wheel_policy_available();
        let disabled = self.plugins.wheel_quicker_disabled();
        let body = div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .pt(px(9.))
            .border_t_1()
            .border_color(theme::rgb(theme::DIVIDER));
        let Some(shown) = self.wheel_policy_review.clone() else {
            let message = if self.plugin_settings_error.is_some() {
                "无法读取设置，已阻止轮盘中的 Quicker 调用。"
            } else if disabled {
                "轮盘已停用 Quicker，直连不可用时不会回退。"
            } else {
                "轮盘按保存的动作执行。可保留方位，改用本机动作。"
            };
            return body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(caption(message)))
                    .child(
                        small(button(
                            "wheel-local-review",
                            if disabled {
                                "恢复原调用…"
                            } else {
                                "轮盘停用 Quicker…"
                            },
                            Tone::Secondary,
                            editable,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.wheel_policy_available()
                                && this.plugins.wheel_quicker_disabled() == disabled
                            {
                                this.wheel_policy_review = Some(this.wheel_policy_summary());
                                cx.notify();
                            }
                        })),
                    ),
            );
        };
        let details = if shown.disabled {
            "恢复后，所有轮盘重新使用保存的动作，原格可能再次启动 Quicker。"
        } else {
            "所有日常轮盘和以后新增的格子都适用。仅替代能确认用途的普通格，其他识别到的 Quicker 调用会被阻止。直连需要相应插件，失败不回退。"
        };
        body.child(caption(details))
            .when(!shown.disabled, |el| el
                .child(caption(shown.counts()))
                .child(caption("云笔记打开本机收藏，设置菜单编辑当前轮盘。选中文字只读，网址和文件路径先核对。原布局和笔记不改动。")))
            .child(caption("只控制轮盘里的直接调用。程序内部、脚本和其他快捷键不受影响。"))
            .child(div().flex().items_center().gap(px(8.))
                .child(small(button("wheel-local-apply",if shown.disabled { "恢复原调用" } else { "停用轮盘中的 Quicker" },
                    Tone::Primary, editable))
                    .on_click(cx.listener(move |this, _, _, cx| this.confirm_wheel_policy(&shown,cx))))
                .child(small(button("wheel-local-cancel", "取消", Tone::Ghost, true))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.wheel_policy_review = None;
                        cx.notify();
                    }))))
    }
}
