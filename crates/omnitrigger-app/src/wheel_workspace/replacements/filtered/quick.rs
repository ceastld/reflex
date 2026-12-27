//! 应用布局的逐格清单。只保存视图状态，决定仍由筛选草稿中的原始组持有。
#[cfg(test)]
mod tests;
mod ui;
use super::*;

pub(super) const SCROLL: &str = "filter-quick-list";
const PER_PAGE: usize = 8;
const CHANGED: &str = "原格子或筛选范围已变化，请重新核对。";

#[derive(Clone, Default)]
pub(super) struct View {
    pub(super) visible: bool,
    pending: bool,
    page: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    parent: usize,
    offset: usize,
    cell: Cell,
}

#[derive(Clone, Copy)]
enum Decision {
    Keep,
    Omit,
    Replace,
}

impl Draft {
    // 即使页码和目标格没变，批量操作之后也不能接受上一次渲染的逐格点击。
    pub(super) fn refresh_quick(&mut self) {
        if self.quick.visible {
            let _ = Rc::make_mut(&mut self.quick);
        }
    }

    pub(super) fn quick_active(&self) -> bool {
        self.quick.visible && self.application().is_some() && matches!(self.step, Step::Select)
    }

    fn decision_at(&self, place: Place) -> Option<&Pick> {
        let row = self.rows.get(place.parent)?;
        if row.group.cells.get(place.offset) != Some(&place.cell) {
            return None;
        }
        match &row.pick {
            Pick::Individual(parts) => {
                let part = parts.get(place.offset)?;
                (part.group.cells.as_slice() == [place.cell]).then_some(&part.pick)
            }
            pick => Some(pick),
        }
    }

    // 应用最多 192 格。A、B、A 这类交错调用按原序列出，场景重叠也不按方位合并。
    fn quick_places(&self) -> Vec<Place> {
        let mut places = Vec::new();
        for (parent, row) in self.rows.iter().enumerate() {
            for (offset, &cell) in row.group.cells.iter().enumerate() {
                let place = Place {
                    parent,
                    offset,
                    cell,
                };
                if !self.quick.pending || matches!(self.decision_at(place), Some(Pick::Keep)) {
                    places.push(place);
                }
            }
        }
        places.sort_unstable_by_key(|place| place.cell.key());
        places
    }

    fn quick_page(&self, len: usize) -> usize {
        self.quick.page.min(len.saturating_sub(1) / PER_PAGE)
    }

    fn quick_decide(
        &mut self,
        shown: &Rc<View>,
        position: usize,
        place: Place,
        decision: Decision,
        catalog: &Catalog<'_>,
    ) -> Result<(), String> {
        if !self.quick_active() || !Rc::ptr_eq(&self.quick, shown) || position >= PER_PAGE {
            return Err(CHANGED.into());
        }
        let places = self.quick_places();
        let page = self.quick_page(places.len());
        if places.get(page * PER_PAGE + position) != Some(&place)
            || self.decision_at(place).is_none()
        {
            return Err(CHANGED.into());
        }
        let row = &self.rows[place.parent];
        if row.group.source_cell(&self.source, place.cell).is_none() {
            return Err(CHANGED.into());
        }
        // 浏览清单时不拆组。编辑一格时复核原有整组候选能否逐格沿用。
        let split = row.group.count > 1;
        let previous = if split {
            self.split_group(place.parent, catalog)?
        } else {
            None
        };
        match decision {
            Decision::Keep | Decision::Omit => {
                let row = &mut self.rows[place.parent];
                let target = match row {
                    Row {
                        pick: Pick::Individual(parts),
                        ..
                    } => &mut parts[place.offset],
                    single => single,
                };
                target.toggle_manual(matches!(decision, Decision::Omit));
            }
            Decision::Replace => {
                let index = if split {
                    self.step = Step::Cells(place.parent);
                    place.offset
                } else {
                    place.parent
                };
                if let Err(reason) = self.open_choices(index, catalog) {
                    if let Some(pick) = previous {
                        self.rows[place.parent].pick = pick;
                    }
                    self.step = Step::Select;
                    return Err(reason);
                }
                if let Step::Candidates { restore, .. } = &mut self.step {
                    *restore = previous;
                }
            }
        }
        Rc::make_mut(&mut self.quick).page = page;
        Ok(())
    }
}

impl Workspace {
    fn quick_source_current(&self, shown: &Rc<View>) -> bool {
        if self.page != crate::Page::Wheels
            || self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
        {
            return false;
        }
        let (Some(panel), Some(index)) = (&self.wheel_replacements, self.selected_wheel_index())
        else {
            return false;
        };
        panel.filtered.as_ref().is_some_and(|draft| {
            Rc::ptr_eq(&draft.quick, shown)
                && matches!(draft.step, Step::Select)
                && draft.application().is_some()
                && self.wheels.wheels.get(index) == Some(&draft.source)
                && panel.scope(self.wheel_scope.as_ref()) == draft.scope
        })
    }

    fn edit_quick(
        &mut self,
        shown: &Rc<View>,
        position: usize,
        place: Place,
        decision: Decision,
        cx: &mut Context<Self>,
    ) {
        if !self.quick_source_current(shown) {
            return;
        }
        let Some(draft) = self
            .wheel_replacements
            .as_mut()
            .and_then(|panel| panel.filtered.as_mut())
        else {
            return;
        };
        let catalog =
            Catalog::new(&self.wheels, self.triggers.bindings()).for_filter(draft.search_site);
        self.error = draft
            .quick_decide(shown, position, place, decision, &catalog)
            .err();
        if self.error.is_none() && matches!(decision, Decision::Replace) {
            self.smooth_scroll.cancel(SCROLL);
            self.reset_external_scroll();
        }
        cx.notify();
    }

    pub(super) fn choose_filtered_candidate(
        &mut self,
        shown: &Rc<[Candidate]>,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.page != crate::Page::Wheels
            || self.recording
            || self.wheels_error.is_some()
            || self.wheel_cell.is_some()
        {
            return;
        }
        let (Some(panel), Some(wheel)) = (&self.wheel_replacements, self.selected_wheel_index())
        else {
            return;
        };
        let Some(draft) = &panel.filtered else {
            return;
        };
        let Step::Candidates {
            choices,
            index: row,
            ..
        } = &draft.step
        else {
            return;
        };
        if !Rc::ptr_eq(shown, choices)
            || self.wheels.wheels.get(wheel) != Some(&draft.source)
            || panel.scope(self.wheel_scope.as_ref()) != draft.scope
        {
            return;
        }
        let Some(choice) = choices.get(index) else {
            return;
        };
        self.error = self.group_unavailable(&draft.selection()[*row].group, &choice.action);
        if self.error.is_none() {
            if let Some(draft) = self.filtered_mut() {
                draft.choose(index);
            }
        }
        cx.notify();
    }
}
