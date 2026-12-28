use super::{
    super::{detail_line, layout},
    Cell, Choice, Kind, NoteTarget, Undo, WheelDefinition, Workspace,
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
            Self::Settings => "改为「编辑轮盘」后，点此格会打开所在布局的编辑页，不启动外部程序。",
            Self::Page => "不清空 Chrome 使用的网页收藏。其他应用仍需要此入口时请保留。",
            Self::Note => "只改选中的入口。旧笔记和同步设置不会迁移，仍需原服务时请保留。",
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

impl Undo {
    pub(super) fn labels(&self) -> (String, String) {
        let count = self.count;
        let restored = format!("已恢复 {count} 格的原动作和方位。");
        match self.history_added {
            None if self.replacements == 0 => (format!("撤销清空 {count} 格"), restored),
            None => (format!("撤销调整 {count} 格"), restored),
            Some(added) if self.replacements + added < count => {
                let cleared = count - self.replacements - added;
                let action = if count == cleared { "清空" } else { "调整" };
                let message = if added == 0 {
                    restored
                } else {
                    format!("已恢复原格，移除 Chrome 新增的 {added} 格。")
                };
                (format!("撤销{action} {count} 格"), message)
            }
            Some(0) => (format!("撤销直连 {count} 格"), restored),
            Some(added) if count == added => (
                format!("撤销直连 · Chrome 新增 {added} 格"),
                format!("已移除 Chrome 新增的 {added} 格。"),
            ),
            Some(added) => {
                let replaced = count - added;
                (
                    format!("撤销直连 {replaced} 格及 Chrome 新增 {added} 格"),
                    format!("已恢复 {replaced} 格的原动作，移除 Chrome 新增的 {added} 格。"),
                )
            }
        }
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
            .map(|kind| match kind {
                Kind::Settings => "设置菜单（可改为编辑轮盘）",
                Kind::Note => "云笔记（可改用 EaClip）",
                other => other.name(),
            })
            .collect::<Vec<_>>()
            .join("、");
        let summary = format!("{names}。默认全部保留。");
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
        let (label, restored) = record.labels();
        let (id, scope) = if record.history_added.is_some() {
            ("history-undo", "只撤销本次轮盘直连，不改快捷键。")
        } else {
            ("retire-undo", "可恢复上次调整的旧入口。")
        };
        let info = format!("「{}」{scope}再改轮盘或退出程序后失效。", record.saved.name);
        let restore = small(button(id, label, Tone::Secondary, true)).on_click(cx.listener(
            move |this, _, _, cx| {
                if !this
                    .home
                    .wheel_undo
                    .as_ref()
                    .is_some_and(|current| Rc::ptr_eq(current, &record))
                {
                    return;
                }
                this.home.notice = Some(match this.undo_retirement(&record, cx) {
                    Ok(()) => restored.clone(),
                    Err(reason) => reason,
                });
                cx.notify();
            },
        ));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(restore)
                .child(detail_line(info, theme::TEXT_SOFT).min_w_0().flex_1()),
        )
    }

    fn settings_picker(&self, choice: &Rc<Choice>, cx: &mut Context<Self>) -> Div {
        let mut menu = div().flex().items_center().flex_wrap().gap(px(6.));
        for (id, label, edit) in [
            ("retire-settings-clear", "清空", false),
            ("retire-settings-edit", "设置菜单 → 编辑轮盘", true),
        ] {
            let draft = choice.clone();
            let tone = if edit != choice.edit_settings {
                Tone::Secondary
            } else if edit {
                Tone::Primary
            } else {
                Tone::DangerSolid
            };
            menu = menu.child(small(button(id, label, tone, true)).on_click(
                cx.listener(move |this, _, _, cx| this.set_edit_settings(&draft, edit, cx)),
            ));
        }
        let chrome = choice.cells.iter().any(|cell| {
            cell.kind == Kind::Settings
                && cell.layout > 0
                && choice.source.wheel.app_overrides[cell.layout - 1]
                    .process
                    .eq_ignore_ascii_case("chrome.exe")
        });
        menu.when(chrome, |el| {
            el.child(detail_line(
                "若要改作文件菜单，请保留 Chrome 这格，到「Chrome 直连」核对。",
                theme::TEXT_SOFT,
            ))
        })
    }

    fn note_target_picker(&self, choice: &Rc<Choice>, cx: &mut Context<Self>) -> Div {
        let mut menu = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .child(detail_line("选中的云笔记格", theme::TEXT_SOFT));
        for (index, target) in NoteTarget::ALL.into_iter().enumerate() {
            let draft = choice.clone();
            let selected = choice.note_target == target;
            let tone = match (selected, target) {
                (false, _) => Tone::Secondary,
                (true, NoteTarget::Clear) => Tone::DangerSolid,
                (true, _) => Tone::Primary,
            };
            menu = menu.child(
                small(button(("retire-note", index), target.label(), tone, true)).on_click(
                    cx.listener(move |this, _, _, cx| this.set_note_target(&draft, target, cx)),
                ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(menu)
            .child(detail_line(choice.note_target.hint(), theme::TEXT_SOFT))
    }

    pub(in crate::reflex_home) fn retirement_review(
        &self,
        choice: &Rc<Choice>,
        cx: &mut Context<Self>,
    ) -> Div {
        let source = &choice.source.wheel;
        let mut body=div().flex_none().flex().flex_col().gap(px(14.)).p(px(18.)).bg(theme::rgb(theme::ROW)).rounded(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("「{}」清理旧入口",source.name)))
            .child(detail_line("点选格子，再点一次取消。红色表示清空，蓝色表示原位替换。清空后数字键 1–8 对应的动作可能前移。",theme::TEXT_SOFT));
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
                let replace = choice.replaces(kind);
                let tone = match (active, replace) {
                    (false, _) => Tone::Secondary,
                    (true, true) => Tone::Primary,
                    (true, false) => Tone::Danger,
                };
                let draft = choice.clone();
                let select =
                    small(button(("retire-cell", index), title, tone, true))
                        .when(active && !replace, |el| {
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
                        .when(kind == Kind::Settings, |el| {
                            el.child(self.settings_picker(choice, cx))
                        })
                        .when(kind == Kind::Note, |el| {
                            el.child(self.note_target_picker(choice, cx))
                        })
                        .child(rows),
                );
            }
        }
        let count = choice.count();
        let notes = choice.note_count();
        if notes > 0 {
            body = body.children(self.inline_eaclip_setup(cx));
        }
        let error = if count > 0 {
            self.retirement_preview(choice).err()
        } else {
            None
        };
        let active = error.is_none() && count > 0;
        let draft = choice.clone();
        let save = button(
            "retire-save",
            choice.action_label(),
            if count > choice.replacement_count() {
                Tone::DangerSolid
            } else {
                Tone::Primary
            },
            active,
        )
        .when(active, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if !this.reviewing_retirement(&draft) {
                    return;
                }
                this.home.notice = Some(match this.save_retirement(&draft, cx) {
                    Ok(()) => format!(
                        "已完成「{}」。其他动作未移动，呼出组合未变。",
                        draft.action_label()
                    ),
                    Err(reason) => reason,
                });
                cx.notify();
            }))
        });
        let draft = choice.clone();
        let back = button("retire-back", "返回", Tone::Ghost, true)
            .on_click(cx.listener(move |this, _, _, cx| this.close_retirement(&draft, cx)));
        let tip = if self.home.wheel_undo.is_some() {
            "保存后只能撤销本次，之前的恢复记录将失效。"
        } else {
            "本次运行期间，在下一次修改轮盘前可撤销。"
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
