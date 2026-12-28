use super::{
    super::{detail_line, layout},
    Cell, Choice, Kind, WheelDefinition, Workspace,
};
use crate::{button, small, theme, wheel_workspace::RING_NAMES, Tone};
use gpui::{div, prelude::*, px, Context, Div, FontWeight};
use std::rc::Rc;

impl Kind {
    const ALL: [Self; 4] = [Self::Settings, Self::Page, Self::Note, Self::Hidden];

    fn name(self) -> &'static str {
        match self {
            Self::Settings => "设置菜单",
            Self::Page => "网页收藏",
            Self::Note => "云笔记",
            Self::Hidden => "贴边隐藏",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Settings => "如果还想把 Chrome 的设置格换成文件菜单，请先用「Chrome 直连」。",
            Self::Page => "不清空 Chrome 使用的网页收藏。其他应用仍需要此入口时请保留。",
            Self::Note => "只移除启动入口，不会迁移或删除笔记。仍在使用旧库或同步时请保留。",
            Self::Hidden => "仅列出原来已经停用的格子。",
        }
    }
}

impl Cell {
    fn label(&self, wheel: &WheelDefinition) -> String {
        let (name, slots) = if self.layout == 0 {
            ("通用", &wheel.slots)
        } else {
            let app = &wheel.app_overrides[self.layout - 1];
            let name = match app.process.as_str() {
                "@desktop" => "桌面",
                process => process,
            };
            (name, &app.slots)
        };
        let Some(position) = slots[self.index].position else {
            return name.to_owned();
        };
        format!(
            "{name} · {} {}/{}",
            RING_NAMES[usize::from(position.ring)],
            position.sector + 1,
            position.sectors
        )
    }
}

impl Workspace {
    pub(in crate::reflex_home::direct) fn retirement_entry(
        &self,
        wheel: &WheelDefinition,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let choice = Rc::new(self.retirement_choice(wheel)?);
        let names = Kind::ALL
            .into_iter()
            .filter(|k| choice.cells.iter().any(|cell| cell.kind == *k))
            .map(Kind::name)
            .collect::<Vec<_>>()
            .join("、");
        let summary = format!("{names}。按布局选格，默认全部保留。");
        let enabled = self.home_idle();
        let open = small(button(
            ("retire-entry", index),
            "清理旧入口…",
            Tone::Secondary,
            enabled,
        ))
        .when(enabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                this.open_retirement(choice.clone(), cx);
            }))
        });
        Some(layout::route_row(&wheel.name, summary, open))
    }

    pub(in crate::reflex_home) fn undo_retirement_entry(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let record = self.home.wheel_undo.as_ref()?.clone();
        let count = record.count;
        let info = format!(
            "「{}」可恢复上次清空的旧入口。再改轮盘或退出程序后失效。",
            record.saved.name
        );
        let restore = small(button(
            "retire-undo",
            format!("撤销清空 {count} 格"),
            Tone::Secondary,
            true,
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this
                .home
                .wheel_undo
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, &record))
            {
                return;
            }
            this.home.notice = Some(match this.undo_retirement(&record, cx) {
                Ok(()) => format!("已恢复 {count} 格的原动作和方位。"),
                Err(reason) => reason,
            });
            cx.notify();
        }));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(restore)
                .child(detail_line(info, theme::TEXT_SOFT).min_w_0().flex_1()),
        )
    }

    pub(in crate::reflex_home) fn retirement_review(
        &self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Div {
        let source = &choice.source.wheel;
        let mut body=div().flex_none().flex().flex_col().gap(px(14.)).p(px(18.)).bg(theme::rgb(theme::ROW)).rounded(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("「{}」清理旧入口",source.name)))
            .child(detail_line("点选要清空的格子，再点一次取消。其余动作保留原方位，数字键 1–8 对应的动作可能前移。",theme::TEXT_SOFT));
        for kind in Kind::ALL {
            let mut rows = div().flex().flex_wrap().gap(px(7.));
            let mut any = false;
            for (index, cell) in choice
                .cells
                .iter()
                .enumerate()
                .filter(|(_, cell)| cell.kind == kind)
            {
                any = true;
                let active = choice.selected[index];
                let title = format!("{} {}", if active { "✓" } else { "+" }, cell.label(source));
                let tone = if active {
                    Tone::Danger
                } else {
                    Tone::Secondary
                };
                let draft = choice.clone();
                let select =
                    small(button(("retire-cell", index), title, tone, true))
                        .when(active, |el| {
                            el.bg(theme::rgb(theme::DANGER_BG))
                                .border_1()
                                .border_color(theme::rgb(theme::DANGER))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_retirement(&draft, index, cx)
                        }));
                rows = rows.child(select);
            }
            if any {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(div().flex_none().child(kind.name()))
                                .child(
                                    detail_line(kind.hint(), theme::TEXT_SOFT)
                                        .min_w_0()
                                        .flex_1(),
                                ),
                        )
                        .child(rows),
                );
            }
        }
        let count = choice.count();
        let error = if count > 0 {
            self.check_retirement(&choice.source, source)
                .and_then(|()| choice.preview())
                .and_then(|after| self.check_edited_layout(source, &after))
                .err()
        } else {
            None
        };
        let active = error.is_none() && count > 0;
        let draft = choice.clone();
        let save = button(
            "retire-save",
            if count == 0 {
                "清空所选".to_owned()
            } else {
                format!("清空 {count} 格")
            },
            Tone::DangerSolid,
            active,
        )
        .when(active, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if !this.reviewing_retirement(&draft) {
                    return;
                }
                this.home.notice = Some(match this.save_retirement(&draft, cx) {
                    Ok(()) => format!("已清空 {count} 格。其他动作未移动，呼出组合未变。"),
                    Err(reason) => reason,
                });
                cx.notify();
            }))
        });
        let draft = choice.clone();
        let back = button("retire-back", "返回", Tone::Ghost, true)
            .on_click(cx.listener(move |this, _, _, cx| this.close_retirement(&draft, cx)));
        let tip = if self.home.wheel_undo.is_some() {
            "清空后只能撤销本次，之前的恢复记录将失效。"
        } else {
            "本次运行期间，在下一次修改轮盘前可撤销清空。"
        };
        body.when_some(error, |el, message| {
            el.child(detail_line(message, theme::RECORD))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(back)
                .child(detail_line(tip, theme::TEXT_SOFT).min_w_0().flex_1())
                .child(save),
        )
    }
}
