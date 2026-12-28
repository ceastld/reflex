//! 按同一轮盘的原始布局与槽位编号替换，不展开场景，也不重排格子。
use super::{direct, legacy_id, routes::Route, ActionSpec, Verb, WheelDefinition};
use crate::selection_actions::{SearchSite, SelectionAction};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[cfg(test)]
mod tests;
mod ui;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Search,
    Links,
    Bookmarks,
    CollectCopy,
    SaveSelectedLink,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Search,
        Self::Links,
        Self::Bookmarks,
        Self::CollectCopy,
        Self::SaveSelectedLink,
    ];

    fn source_label(self) -> &'static str {
        match self {
            Self::Search => "搜索选中",
            Self::Links => "打开网页",
            Self::Bookmarks => Verb::Bookmarks.wheel_label(),
            Self::CollectCopy => "选中收藏",
            Self::SaveSelectedLink => "网页收藏",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::CollectCopy => "选中收藏 → 复制选区收藏",
            Self::SaveSelectedLink => "网页收藏 → 收藏选中网址",
            _ => self.source_label(),
        }
    }

    fn action(self, site: SearchSite) -> ActionSpec {
        match self {
            Self::Search => ActionSpec::Selection(site.action()),
            Self::Links => ActionSpec::Selection(SelectionAction::OpenLinks {}),
            Self::Bookmarks => direct(Verb::Bookmarks),
            Self::CollectCopy => direct(Verb::CollectCopy),
            Self::SaveSelectedLink => direct(Verb::SaveSelectedLink),
        }
    }
}

struct Cell {
    layout: usize,
    index: usize,
    kind: Kind,
}

#[derive(Clone)]
pub(in crate::reflex_home) struct Batch {
    source: Rc<WheelDefinition>,
    cells: Rc<[Cell]>,
    layouts: Vec<bool>,
    kinds: [bool; Kind::ALL.len()],
    site: SearchSite,
}

impl Batch {
    fn new(wheel: &WheelDefinition) -> Option<Self> {
        let (cells, layouts) = Self::scan(wheel, false);
        if cells.is_empty() {
            return None;
        }
        Some(Self {
            source: Rc::new(wheel.clone()),
            cells: cells.into(),
            layouts,
            kinds: Kind::ALL.map(|kind| matches!(kind, Kind::Search | Kind::Links)),
            // 仅本次迁移草稿使用，普通新建动作的默认站点不变。
            site: SearchSite::GoogleHk,
        })
    }

    pub(super) fn route_cells(
        wheel: &WheelDefinition,
    ) -> impl Iterator<Item = (usize, usize, Route)> + '_ {
        let (cells, _) = Self::scan(wheel, true);
        cells.into_iter().filter_map(move |cell| {
            let route = match cell.kind {
                Kind::Search => Route::SearchPrefix,
                Kind::Links => Route::OpenLinks,
                Kind::Bookmarks => Route::EaClip(Verb::Bookmarks),
                Kind::CollectCopy => Route::EaClip(Verb::CollectCopy),
                Kind::SaveSelectedLink => {
                    let process = cell
                        .layout
                        .checked_sub(1)
                        .map(|index| wheel.app_overrides[index].process.as_str());
                    match process {
                        Some(p) if p.eq_ignore_ascii_case("chrome.exe") => {
                            Route::EaClip(Verb::SavePageLink)
                        }
                        Some(p) if p.starts_with('@') || p.eq_ignore_ascii_case("chrome") => {
                            return None
                        }
                        _ => Route::EaClip(Verb::SaveSelectedLink),
                    }
                }
            };
            Some((cell.layout, cell.index, route))
        })
    }

    fn scan(wheel: &WheelDefinition, for_routes: bool) -> (Vec<Cell>, Vec<bool>) {
        let mut ids = HashMap::new();
        let mut other_ids = HashSet::new();
        let mut origins = [None; Kind::ALL.len()];
        let mut ambiguous = [false; Kind::ALL.len()];
        let mut cells = Vec::new();
        let mut layouts = Vec::new();
        for (layout, (process, slots)) in std::iter::once((None, &wheel.slots))
            .chain(
                wheel
                    .app_overrides
                    .iter()
                    .map(|app| (Some(app.process.as_str()), &app.slots)),
            )
            .enumerate()
        {
            layouts.push(process.is_none_or(|p| {
                p.eq_ignore_ascii_case("chrome.exe") || p.eq_ignore_ascii_case("@desktop")
            }));
            // Chrome 的同名旧格由“Chrome 直连”单独核对，不能拿来推断选区用途。
            let allow_link = process.is_none_or(|p| {
                !p.starts_with('@')
                    && !p.eq_ignore_ascii_case("chrome.exe")
                    && !p.eq_ignore_ascii_case("chrome")
            }) && !slots.iter().any(|s| {
                s.label.trim() == Verb::SaveSelectedLink.wheel_label()
                    || matches!(&s.action, ActionSpec::Plugin(reference)
                        if Verb::from_wheel_action(reference) == Some(Verb::SaveSelectedLink))
            });
            for (index, slot) in slots.iter().enumerate() {
                if slot.scene.is_some() && !for_routes {
                    continue;
                }
                let Some(id) = legacy_id(&slot.action) else {
                    continue;
                };
                let Some(kind) = Kind::ALL
                    .into_iter()
                    .find(|k| slot.label == k.source_label())
                else {
                    if for_routes || allow_link {
                        other_ids.insert(id);
                    }
                    continue;
                };
                if kind == Kind::SaveSelectedLink && !allow_link && !for_routes {
                    continue;
                }
                // 命令行核对的是编号。场景格与其他用途冲突时，不牵连同名但编号不同的普通格。
                if let Some((other, source)) = ids.insert(id, (kind, &slot.action)) {
                    // 同编号收藏若实际启动的是不同程序路径，也不能推断用途。
                    let different_source =
                        matches!(kind, Kind::CollectCopy | Kind::SaveSelectedLink)
                            && source != &slot.action;
                    if for_routes && (other != kind || different_source) {
                        other_ids.insert(id);
                    } else if other != kind {
                        ambiguous[kind as usize] = true;
                        ambiguous[other as usize] = true;
                    }
                }
                // 方案需排除其他用途共用的编号，场景格只参与编号核对，不作候选。
                if slot.scene.is_some() {
                    continue;
                }
                let origin = origins[kind as usize].get_or_insert(&slot.action);
                ambiguous[kind as usize] |= *origin != &slot.action;
                cells.push(Cell {
                    layout,
                    index,
                    kind,
                });
            }
        }
        // 手动选择布局时仍只对「收藏选中网址」检查自定义旧格。命令行方案对每项检查。
        for kind in Kind::ALL {
            if for_routes || kind == Kind::SaveSelectedLink {
                let i = kind as usize;
                ambiguous[i] |= origins[i]
                    .and_then(legacy_id)
                    .is_some_and(|id| other_ids.contains(&id));
            }
        }
        cells.retain(|c| !ambiguous[c.kind as usize]);
        (cells, layouts)
    }

    fn toggle_layout(&mut self, index: usize) {
        if let Some(value) = self.layouts.get_mut(index) {
            *value = !*value;
        }
    }

    fn toggle_kind(&mut self, kind: Kind) {
        let value = &mut self.kinds[kind as usize];
        *value = !*value;
    }

    fn chosen(&self) -> impl Iterator<Item = &Cell> {
        self.cells
            .iter()
            .filter(|cell| self.layouts[cell.layout] && self.kinds[cell.kind as usize])
    }

    fn counts(&self) -> [usize; Kind::ALL.len()] {
        let mut counts = [0; Kind::ALL.len()];
        for cell in self.chosen() {
            counts[cell.kind as usize] += 1;
        }
        counts
    }

    fn check(&self, unavailable: impl Fn(&ActionSpec) -> Option<String>) -> Result<(), String> {
        let counts = self.counts();
        if counts == [0; Kind::ALL.len()] {
            return Err("请选择布局，并开启至少一项该布局中的操作。".into());
        }
        for kind in Kind::ALL {
            if counts[kind as usize] > 0 {
                if let Some(reason) = unavailable(&kind.action(self.site)) {
                    return Err(format!("「{}」不可用。{reason}", kind.label()));
                }
            }
        }
        Ok(())
    }

    fn apply(
        &self,
        wheel: &mut WheelDefinition,
        unavailable: impl Fn(&ActionSpec) -> Option<String>,
    ) -> Result<(), String> {
        if *wheel != *self.source {
            return Err("轮盘已变化，本批未保存。请返回重新核对。".into());
        }
        self.check(unavailable)?;
        for cell in self.chosen() {
            let slots = match cell.layout {
                0 => &mut wheel.slots,
                n => &mut wheel.app_overrides[n - 1].slots,
            };
            slots[cell.index].action = cell.kind.action(self.site);
        }
        Ok(())
    }
}
