use super::super::location;
use super::*;
use crate::wheel_workspace::chrome_links;

fn note(layout: Option<&str>, slot: &WheelSlot, scenes: &CompiledScenes) -> Option<&'static str> {
    if chrome_links::needs_file_selection(&slot.action) {
        return chrome_links::files_mismatch(
            layout,
            slot.scene.as_deref().map(|name| (scenes, name)),
        )
        .or(Some("桌面或资源管理器选中文件，核对后只收藏路径"));
    }
    if chrome_links::needs_chrome_page(&slot.action) {
        if chrome_links::layout_mismatch(layout, &slot.action).is_some()
            || slot
                .scene
                .as_deref()
                .is_some_and(|s| chrome_links::scene_excludes_chrome(scenes, s))
        {
            return Some("当前布局或场景不适用 Chrome 网页动作");
        }
        return Some("需要 Chrome 前台和浏览器连接器");
    }
    if Kind::Connector.matches(&slot.action) {
        if Kind::EaClip.matches(&slot.action) {
            return Some("需要连接器和扩展的书签权限");
        }
        return Some("需要浏览器连接器");
    }
    None
}

impl Workspace {
    fn navigate_inventory(&mut self, from: Cursor, to: Cursor, cx: &mut Context<Self>) {
        if self
            .wheel_replacements
            .as_mut()
            .and_then(|panel| panel.inventory.as_mut())
            .is_some_and(|inventory| inventory.navigate(from, to))
        {
            self.reset_external_scroll();
            cx.notify();
        }
    }

    fn inventory_pager(&self, inventory: &Inventory, row: usize, cx: &mut Context<Self>) -> Div {
        let from = inventory.cursor;
        let pages = inventory.pages();
        let mut pager = div().flex().items_center().justify_between();
        for (id, label, next) in [
            ("inventory-prev", "上一页", from.page.checked_sub(1)),
            (
                "inventory-next",
                "下一页",
                (from.page + 1 < pages).then_some(from.page + 1),
            ),
        ] {
            if id == "inventory-next" {
                pager = pager.child(caption(format!("{} / {pages}", from.page + 1)));
            }
            pager = pager.child(
                small(button((id, row), label, Tone::Secondary, next.is_some())).when_some(
                    next,
                    |button, page| {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.navigate_inventory(from, Cursor { page, ..from }, cx);
                        }))
                    },
                ),
            );
        }
        pager
    }

    fn inventory_card(
        &self,
        inventory: &Inventory,
        cell: Cell,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some((layout, slot)) = cell.get(&inventory.source) else {
            return div();
        };
        let enabled = !self.recording && self.wheels_error.is_none();
        let source = Rc::clone(&inventory.source);
        let cursor = inventory.cursor;
        let title = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(slot.label.clone()),
            )
            .child(
                small(button(
                    ("inventory-locate", index),
                    "定位",
                    Tone::Secondary,
                    enabled,
                ))
                .flex_none()
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.locate_inventory_slot(&source, cursor, cell, cx);
                    }))
                }),
            );
        let description = kind::summary(&slot.action);
        let place = location::slot_location(layout, cell.slot, slot);
        let body = stack()
            .gap(px(4.))
            .child(title)
            .child(caption(place).w_full())
            .child(
                caption(description)
                    .text_color(rgb(theme::TEXT_MUTED))
                    .w_full(),
            )
            .when_some(note(layout, slot, &self.wheel_scenes), |el, text| {
                el.child(caption(text).w_full().text_color(rgb(theme::ACCENT_2)))
            });
        card().flex_none().p(px(10.)).child(body)
    }

    pub(in crate::wheel_workspace::replacements) fn inventory_list(
        &self,
        inventory: &Inventory,
        wheel: &WheelDefinition,
        scope: &ReplacementScope,
        cx: &mut Context<Self>,
    ) -> Div {
        if inventory.source.as_ref() != wheel || inventory.scope != *scope {
            return stack().child(caption("轮盘或范围已变化，请关闭后重新打开清单。").w_full());
        }
        if inventory.groups.is_empty() {
            return stack()
                .child(caption("当前范围没有单独配置的格子，可切换到全部布局。").w_full());
        }
        let from = inventory.cursor;
        let mut filters = div().w_full().flex().flex_wrap().gap(px(6.));
        for (i, (kind, cells)) in inventory.groups.iter().enumerate() {
            let kind = *kind;
            let label = format!("{} {}", kind.label(), cells.len());
            let active = kind == from.kind;
            let tone = if active {
                Tone::Primary
            } else {
                Tone::Secondary
            };
            filters = filters.child(
                small(button(("inventory-kind", i), label, tone, true))
                    .flex_none()
                    .when(!active, |button| {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.navigate_inventory(from, Cursor { kind, page: 0 }, cx);
                        }))
                    }),
            );
        }
        let overlap = inventory.cells(Kind::EaClip).iter().any(|cell| {
            cell.get(wheel)
                .is_some_and(|(_, slot)| Kind::Connector.matches(&slot.action))
        });
        let mut panel = stack().child(filters).child(
            caption(if overlap {
                "同一格可同时需要 EaClip 和连接器。全部按格计数，不检查实时连接或脚本内容。"
            } else {
                "按配置逐格统计，不检查安装状态、实时连接或脚本内容。"
            })
            .w_full(),
        );
        let paged = inventory.pages() > 1;
        if paged {
            panel = panel.child(self.inventory_pager(inventory, 0, cx));
        }
        let visible = inventory.visible();
        for (index, &cell) in visible.iter().enumerate() {
            panel = panel.child(self.inventory_card(inventory, cell, index, cx));
        }
        if paged && visible.len() > 3 {
            panel = panel.child(self.inventory_pager(inventory, 1, cx));
        }
        panel
    }
}
