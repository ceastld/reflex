//! Chrome 预览只移动本次新增格。通用格、既有布局与场景格都参与占位。
use super::{plan, Picker, CHANGED};
use crate::{
    wheel_workspace::{place_slot, position_slots, slot_at, view_geometry},
    wheels::{WheelAccent, WheelDefinition, WheelSlot},
    Context, Workspace,
};
use std::rc::Rc;

impl Picker {
    fn layout_index(&self) -> usize {
        if self.separate {
            1
        } else if self.inheriting() {
            2
        } else {
            0
        }
    }

    pub(super) fn has_positions(&self) -> bool {
        !self.positions[self.layout_index()].is_empty()
    }

    pub(super) fn reset_positions(&mut self) {
        self.moving = None;
        let index = self.layout_index();
        self.positions[index].clear();
    }

    pub(crate) fn moving_cell(&self) -> Option<(u8, u8)> {
        self.moving
    }

    // 先给手动摆过的动作留位，其余交给同一个自动排位算法。同一目录项换了
    // 搜索站点或收藏方式后仍在原位置，取消勾选的项不占位。
    pub(super) fn slots(&self) -> Result<Vec<WheelSlot>, String> {
        let manual = &self.positions[self.layout_index()];
        if manual.is_empty() {
            return plan::arrange(self.original(), self.choices(), self.picks());
        }
        let mut fixed = self.original().to_vec();
        position_slots(&mut fixed);
        for &(index, position) in manual {
            let choice = self.choices().get(index).ok_or(CHANGED)?;
            if self.picks()[index] && !self.present(choice) {
                fixed.push(WheelSlot {
                    label: choice.label.to_owned(),
                    action: choice.action.clone(),
                    position: Some(position),
                    scene: None,
                });
            }
        }
        plan::arrange(&fixed, self.choices(), self.picks())
    }

    fn wheel_view(&self, mut slots: Vec<WheelSlot>) -> WheelDefinition {
        position_slots(&mut slots);
        WheelDefinition {
            id: self.source.id.clone(),
            name: "Chrome".into(),
            accent: if self.separate {
                WheelAccent::Mint
            } else {
                self.source.accent
            },
            slots,
            app_overrides: Vec::new(),
        }
    }

    // 展示副本先按完整布局划分方位。同一位置有普通格时优先显示普通格，
    // 否则只提示场景占位。标记不参与存储、动作判断或排序。
    pub(super) fn stage_view(&self, slots: Vec<WheelSlot>) -> WheelDefinition {
        let mut view = self.wheel_view(slots);
        for (i, slot) in view.slots.iter_mut().enumerate() {
            if slot.scene.is_some() {
                slot.label = "场景".into();
            } else if i >= self.original().len() {
                slot.label.insert(0, '＋');
            }
        }
        view.slots.sort_by_key(|slot| slot.scene.is_some());
        view
    }

    pub(super) fn pick_cell(&mut self, cell: (u8, u8)) -> Result<(), String> {
        let mut view = self.wheel_view(self.slots()?);
        let locked = self.original().len();
        let (ring, sector) = cell;
        if view_geometry(&view)
            .get(usize::from(ring))
            .is_none_or(|&(total, _)| sector >= total)
        {
            return Err("这个方位已不存在，请重新选择。".into());
        }
        let target = slot_at(&view, ring, sector);
        if target.is_some_and(|index| index < locked) {
            return Err("该位置已由原布局或场景占用，请选择空格或新增动作。".into());
        }
        let Some((from_ring, from_sector)) = self.moving else {
            if target.is_none() {
                return Err("先点一个新增动作，再点要放入的空格。".into());
            }
            self.moving = Some(cell);
            return Ok(());
        };
        if self.moving == Some(cell) {
            self.moving = None;
            return Ok(());
        }
        let from = slot_at(&view, from_ring, from_sector)
            .filter(|&i| i >= locked)
            .ok_or(CHANGED)?;
        place_slot(&mut view, from, ring, sector)?;
        // 记下这次看到的新增格方位，避免重新排位挪走未点选的动作。
        let mut positions = Vec::new();
        for slot in &view.slots[locked..] {
            let index = self
                .choices()
                .iter()
                .enumerate()
                .find(|(index, c)| self.picks()[*index] && c.action == slot.action)
                .map(|(i, _)| i)
                .ok_or(CHANGED)?;
            positions.push((index, slot.position.ok_or(CHANGED)?));
        }
        let layout = self.layout_index();
        self.positions[layout] = positions;
        self.moving = None;
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn pick_chrome_cell(
        &mut self,
        shown: &Rc<Picker>,
        cell: (u8, u8),
        cx: &mut Context<Self>,
    ) {
        if self.recording || !self.picker_shown(shown) {
            return;
        }
        if let Some(current) = &mut self.chrome_picker {
            self.error = Rc::make_mut(current).pick_cell(cell).err();
            self.wheel_hover = None;
            cx.notify();
        }
    }

    pub(super) fn reset_chrome_positions(&mut self, shown: &Rc<Picker>, cx: &mut Context<Self>) {
        if self.recording || !self.picker_shown(shown) {
            return;
        }
        if let Some(current) = &mut self.chrome_picker {
            Rc::make_mut(current).reset_positions();
            self.wheel_hover = None;
            self.error = None;
            cx.notify();
        }
    }
}
