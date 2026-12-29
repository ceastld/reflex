//! 从已保存的轮盘核对直连，不创建、替换或丢弃外部方案。
use super::*;
use omnitrigger_core::ExcludedApplications;
use routes::{Change, Picks};

pub(in crate::reflex_home) struct Local {
    pub(super) change: Rc<Change>,
    pub(super) quick: Rc<Picks>,
    bindings: Vec<settings::Binding>,
    excluded: ExcludedApplications,
}

impl Local {
    /// 接续中保留的笔记用途可能与当前轮盘重新生成的默认用途不同。
    pub(super) fn same_batch(&self, other: &Self) -> bool {
        let a = &self.change;
        let b = &other.change;
        a.before == b.before
            && a.rows.len() == b.rows.len()
            && a.rows.iter().all(|row| {
                b.rows.iter().any(|candidate| {
                    row == candidate
                        || (row.label == "云笔记"
                            && row.label == candidate.label
                            && row.process == candidate.process
                            && row.position == candidate.position)
                })
            })
    }
}

impl Workspace {
    fn local_batch(&self, (change, quick): (Change, Picks)) -> Rc<Local> {
        Rc::new(Local {
            bindings: self.retirement_bindings(&change.before),
            excluded: self.excluded_applications.saved().clone(),
            change: Rc::new(change),
            quick: Rc::new(quick),
        })
    }

    pub(super) fn active_local(&self) -> Option<&Local> {
        match (&self.home.wheel_batch, &self.home.draft) {
            (Some(Review::Local(local)), None) => Some(local),
            _ => None,
        }
    }

    pub(super) fn active_routes(&self) -> Option<&Rc<Change>> {
        if self.home.wheel_batch.is_some() {
            self.active_local().map(|local| &local.change)
        } else {
            self.home.draft.as_ref()?.routes.as_ref()
        }
    }

    // 从首页直接进入快选时，返回即取消。从逐格调整进入则要还原用户之前的勾选。
    pub(super) fn quick_from_local_list(&self) -> bool {
        self.active_local().is_some_and(|local| {
            self.home
                .route_previous
                .as_ref()
                .is_some_and(|p| Rc::ptr_eq(p, &local.quick))
        })
    }

    pub(super) fn local_routes_current(&self, local: &Local) -> bool {
        let wheel = &local.change.before;
        !self.test_data
            && !self.legacy_close_requested
            && self.wheels_error.is_none()
            && self.wheels.wheels.contains(wheel)
            && self.uses_wheel(wheel)
            && self.retirement_bindings(wheel) == local.bindings
            && self.excluded_applications.saved() == &local.excluded
    }

    pub(super) fn remaining_routes(
        &self,
        previous: &Change,
        quick: &Picks,
        saved: &WheelDefinition,
    ) -> Option<Rc<Local>> {
        routes::remaining_batch(
            previous,
            quick,
            saved,
            self.triggers.bindings(),
            self.excluded_applications.saved(),
        )
        .map(|batch| self.local_batch(batch))
    }

    pub(crate) fn refresh_local_routes(&mut self) {
        self.home.local_routes.clear();
        if self
            .home
            .route_continue
            .as_ref()
            .is_some_and(|l| !self.local_routes_current(l))
        {
            self.home.route_continue = None;
        }
        if self.test_data
            || self.legacy_close_requested
            || self.wheels_error.is_some()
            || self.home.draft.is_some()
            || self.home.invalid.is_some()
        {
            return;
        }
        for wheel in &self.wheels.wheels {
            if !self.uses_wheel(wheel) {
                continue;
            }
            for batch in routes::local_batches(
                wheel,
                self.triggers.bindings(),
                self.excluded_applications.saved(),
            ) {
                let local = self.local_batch(batch);
                self.home.local_routes.push(local);
            }
        }
    }

    pub(super) fn open_local_routes(&mut self, shown: &Rc<Local>, cx: &mut Context<Self>) {
        if !self.home_idle()
            || !self
                .home
                .route_continue
                .iter()
                .chain(&self.home.local_routes)
                .any(|entry| Rc::ptr_eq(shown, entry))
        {
            return;
        }
        if !self.local_routes_current(shown) {
            self.reload_home(cx);
            self.home.notice = Some("轮盘或呼出组合已变化，请重新核对。".into());
            return;
        }
        let local = self.local_batch(((*shown.change).clone(), (*shown.quick).clone()));
        self.home.route_quick = Some(local.quick.clone());
        self.home.route_filter = Default::default();
        self.home.route_previous = Some(local.quick.clone());
        self.home.route_picks = Rc::new((*local.quick).clone());
        self.home.route_extra_count = 0;
        self.home.wheel_batch = Some(Review::Local(local));
        self.home.notice = None;
        self.home.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    pub(in crate::reflex_home) fn local_review(
        &self,
        local: &Rc<Local>,
        cx: &mut Context<Self>,
    ) -> Div {
        self.route_review("核对轮盘直连", &local.change, cx)
    }

    pub(in crate::reflex_home) fn local_route_entries(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let next = self.home.route_continue.as_ref();
        if self.home.local_routes.is_empty() && next.is_none() {
            return None;
        }
        let mut card = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .rounded(px(12.))
            .bg(theme::rgb(theme::ROW))
            .child(detail_line(
                "轮盘直连 · 可按应用核对，确认后原位替换",
                theme::TEXT,
            ));
        for (i, entry) in next.into_iter().chain(&self.home.local_routes).enumerate() {
            let resume = i == 0 && next.is_some();
            let change = &entry.change;
            if !resume && next.is_some_and(|l| l.same_batch(entry)) {
                continue;
            }
            let count = change.rows.len();
            let action = if resume {
                "继续核对"
            } else {
                "核对直连"
            };
            let shown = entry.clone();
            let open = small(button(
                ("local-routes", i),
                format!("{action} {count} 格"),
                Tone::Secondary,
                true,
            ))
            .on_click(cx.listener(move |this, _, _, cx| this.open_local_routes(&shown, cx)));
            let layouts = change
                .rows
                .iter()
                .map(|r| routes::layout_name(r.process.as_deref()))
                .collect::<std::collections::BTreeSet<_>>();
            let scope = if layouts.len() > 3 {
                format!("{} 个布局", layouts.len())
            } else {
                layouts.into_iter().collect::<Vec<_>>().join("、")
            };
            let source = if resume {
                "上次剩余"
            } else {
                "当前轮盘"
            };
            card = card.child(layout::route_row(
                &change.before.name,
                format!(" · {source} · {scope}"),
                open,
            ));
        }
        Some(card)
    }
}
