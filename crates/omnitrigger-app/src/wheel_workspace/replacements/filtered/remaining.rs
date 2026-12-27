//! 核对明细只保留展示信息。省去格子会固定原均分布局的方位，须从校验后的副本读取。
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Area {
    Inside,
    Outside,
}

pub(super) struct RemainingSlot {
    pub(super) label: String,
    pub(super) provider: String,
    pub(super) location: String,
}

#[derive(Default)]
pub(super) struct Remaining {
    inside: Vec<RemainingSlot>,
    outside: Vec<RemainingSlot>,
}

impl Remaining {
    fn from_copy(copy: &WheelDefinition, scope: &ReplacementScope) -> Self {
        let mut result = Self::default();
        for (layout, slots) in layouts(copy) {
            for (index, slot) in slots.iter().enumerate() {
                let ActionSpec::External(action) = &slot.action else {
                    continue;
                };
                let rows = if scope.includes(layout, slot) {
                    &mut result.inside
                } else {
                    &mut result.outside
                };
                rows.push(RemainingSlot {
                    label: slot.label.clone(),
                    provider: external_provider(action),
                    location: slot_location(layout, index, slot),
                });
            }
        }
        result
    }

    pub(super) fn rows(&self, area: Area) -> &[RemainingSlot] {
        match area {
            Area::Inside => &self.inside,
            Area::Outside => &self.outside,
        }
    }

    pub(super) fn first_area(&self) -> Option<Area> {
        [Area::Inside, Area::Outside]
            .into_iter()
            .find(|&area| !self.rows(area).is_empty())
    }
}

pub(super) fn slot_location(layout: Option<&str>, index: usize, slot: &WheelSlot) -> String {
    let layout = match layout {
        Some("@desktop") => "桌面",
        Some(app) => app,
        None => "通用",
    };
    let position = slot_position(index, slot);
    let scene = slot
        .scene
        .as_ref()
        .map(|name| format!(" · 场景 {name}"))
        .unwrap_or_default();
    format!("{layout} · {position}{scene}")
}

impl Draft {
    pub(super) fn start_review(&mut self, copy: &WheelDefinition) {
        self.remaining = Remaining::from_copy(copy, &self.scope);
        self.selection_page = self.page;
        self.step = Step::Review;
        self.page = 0;
    }

    pub(super) fn open_remaining(&mut self, area: Area) -> bool {
        let review_page = match self.step {
            Step::Review => self.page,
            Step::Remaining {
                area: current,
                review_page,
            } if current != area => review_page,
            _ => return false,
        };
        if self.remaining.rows(area).is_empty() {
            return false;
        }
        self.step = Step::Remaining { area, review_page };
        self.page = 0;
        true
    }

    pub(super) fn can_save(&self) -> bool {
        matches!(self.step, Step::Review) && self.page + 1 == self.pages()
    }
}
