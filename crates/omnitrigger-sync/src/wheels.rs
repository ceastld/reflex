//! 跨设备轮盘只携带可移植动作。应用匹配沿用原进程文件名，槽位不携带场景或设备引用。

use crate::{merge_value, ConflictChoice};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub revision: u64,
    pub data: Data,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub base_revision: u64,
    pub data: Data,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    pub wheels: BTreeMap<String, Wheel>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wheel {
    pub name: String,
    pub accent: String,
    pub slots: Vec<Slot>,
    pub apps: BTreeMap<String, Vec<Slot>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub ring: u8,
    pub sector: u8,
    pub sectors: u8,
    #[serde(default)]
    pub half_step: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Action {
    Shortcut(Vec<u16>),
    Window(String),
    Browser(String),
    #[serde(rename = "eaclip")]
    EaClip(String),
    Notification,
    ShowSearch,
    EditWheel,
}

const MAX_WHEELS: usize = 16;
const MAX_APPS: usize = 32;

impl Data {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.wheels.len() > MAX_WHEELS {
            return Err("最多可同步 16 个轮盘。");
        }
        for (id, wheel) in &self.wheels {
            if id.is_empty()
                || id.len() > 64
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return Err("轮盘标识无效。");
            }
            if !valid_label(&wheel.name)
                || !matches!(wheel.accent.as_str(), "mint" | "violet" | "amber")
            {
                return Err("轮盘名称或强调色无效。");
            }
            validate_slots(&wheel.slots)?;
            if wheel.apps.len() > MAX_APPS {
                return Err("每个轮盘最多同步 32 个应用布局。");
            }
            let mut apps = BTreeSet::new();
            for (name, slots) in &wheel.apps {
                if name.is_empty()
                    || name.chars().count() > 260
                    || name.trim() != name
                    || matches!(name.as_str(), "." | "..")
                    || name
                        .chars()
                        .any(|c| c.is_control() || "/\\:<>\"|?*".contains(c))
                    || !apps.insert(name.to_lowercase())
                {
                    return Err("轮盘应用名称无效或重复。");
                }
                validate_slots(slots)?;
            }
        }
        Ok(())
    }
}

fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= 30 && !value.chars().any(char::is_control)
}

fn validate_slots(slots: &[Slot]) -> Result<(), &'static str> {
    if !(1..=48).contains(&slots.len()) {
        return Err("每组同步布局需要 1–48 个槽位。");
    }
    let explicit = slots[0].position.is_some();
    if !explicit && slots.len() > 8 {
        return Err("未指定方位的布局最多包含 8 个槽位。");
    }
    let mut rings = BTreeMap::new();
    let mut positions = BTreeSet::new();
    for slot in slots {
        if slot.position.is_some() != explicit {
            return Err("同组槽位不能混用两种方位格式。");
        }
        if let Some(p) = slot.position {
            if p.ring > 2
                || !(1..=16).contains(&p.sectors)
                || p.sector >= p.sectors
                || !positions.insert((p.ring, p.sector))
            {
                return Err("轮盘方位无效或重复。");
            }
            if rings
                .insert(p.ring, (p.sectors, p.half_step))
                .is_some_and(|old| old != (p.sectors, p.half_step))
            {
                return Err("同一圈必须使用相同的分区数与偏移。");
            }
        }
        if !valid_label(&slot.label) || !slot.action.valid() {
            return Err("轮盘槽位名称或动作无效。");
        }
    }
    Ok(())
}

impl Action {
    fn valid(&self) -> bool {
        match self {
            Self::Shortcut(keys) => valid_shortcut(keys),
            Self::Window(op) => matches!(
                op.as_str(),
                "toggle_maximize" | "restore" | "toggle_topmost" | "minimize" | "close"
            ),
            Self::Browser(op) => matches!(
                op.as_str(),
                "new_tab"
                    | "close_tab"
                    | "reload_tab"
                    | "duplicate_tab"
                    | "toggle_pin"
                    | "toggle_mute"
                    | "next_tab"
                    | "previous_tab"
                    | "go_back"
                    | "go_forward"
                    | "restore_tab"
                    | "new_window"
                    | "open_incognito"
                    | "open_blank"
                    | "copy_url"
                    | "copy_markdown"
                    | "copy_title_url"
            ),
            Self::EaClip(op) => matches!(
                op.as_str(),
                "clip-toggle"
                    | "clip-show"
                    | "search-toggle"
                    | "new-note"
                    | "search-favorites"
                    | "open-favorites"
                    | "file-menu"
                    | "bookmarks"
                    | "reopen"
                    | "collect-selection"
                    | "collect-copy"
                    | "collect-page"
                    | "save-page-link"
                    | "save-selected-link"
                    | "save-typed-link"
                    | "save-selected-files"
                    | "reopen-list"
                    | "clipboard-menu"
                    | "window-menu"
                    | "search-clipboard"
                    | "text-menu"
            ),
            Self::Notification | Self::ShowSearch | Self::EditWheel => true,
        }
    }
}

// 同步服务也在 Linux 上运行。接受的单个快捷键与 Windows 的 validate_shortcut 一致。
fn valid_shortcut(keys: &[u16]) -> bool {
    let Some((&terminal, modifiers)) = keys.split_last() else {
        return false;
    };
    if modifiers.len() > 4 {
        return false;
    }
    let mut used = BTreeSet::new();
    for key in modifiers {
        let family = match key {
            0xa0 | 0xa1 => 0,
            0xa2 | 0xa3 => 1,
            0xa4 | 0xa5 => 2,
            0x5b | 0x5c => 3,
            _ => return false,
        };
        if !used.insert(family) {
            return false;
        }
    }
    matches!(terminal,
        0x08 | 0x09 | 0x0c | 0x0d | 0x13 | 0x14 | 0x1b |
        0x20..=0x39 | 0x41..=0x5a | 0x5d | 0x5f..=0x87 |
        0x90 | 0x91 | 0xa6..=0xb7 | 0xba..=0xc0 | 0xdb..=0xdf | 0xe2 | 0xf6..=0xfe)
}

#[derive(Debug)]
pub struct Merge {
    pub data: Data,
    pub conflicts: Vec<String>,
}

fn position(slot: &Slot) -> Option<(u8, u8)> {
    slot.position.map(|p| (p.ring, p.sector))
}

fn sorted(data: &Data) -> Data {
    let mut data = data.clone();
    for wheel in data.wheels.values_mut() {
        wheel.slots.sort_by_key(position);
        for slots in wheel.apps.values_mut() {
            slots.sort_by_key(position);
        }
    }
    data
}

/// 指定方位后，数组顺序不改变位置。未指定方位的旧布局仍按数组下标比较。
pub fn equivalent(a: &Data, b: &Data) -> bool {
    a == b || sorted(a) == sorted(b)
}

fn keep_order(result: &mut [Slot], source: &[Slot]) {
    if result.first().and_then(position).is_some() {
        result.sort_by_key(|slot| {
            source
                .iter()
                .position(|s| position(s) == position(slot))
                .unwrap_or(usize::MAX)
        });
    }
}

fn restore_order(result: &mut Data, source: &Data) {
    for (id, wheel) in &mut result.wheels {
        let Some(old) = source.wheels.get(id) else {
            continue;
        };
        keep_order(&mut wheel.slots, &old.slots);
        let apps = applications(old);
        for (process, slots) in &mut wheel.apps {
            if let Some((_, prior)) = apps.get(&process.to_lowercase()) {
                keep_order(slots, prior);
            }
        }
    }
}

/// 同一位置的标签与动作是一个整体，防止把一端的标题错误地配到另一端的动作上。
/// 未确认的冲突只供预览，不能提交。选择只影响冲突项。
pub fn reconcile(
    base: &Data,
    local: &Data,
    remote: &Data,
    choice: Option<ConflictChoice>,
) -> Merge {
    let mut resolver = Resolver {
        remote: choice == Some(ConflictChoice::Remote),
        conflicts: Vec::new(),
    };
    let mut data = resolver.wheels(&sorted(base), &sorted(local), &sorted(remote));
    // 优先沿用服务端顺序，新位置按本机原序追加，避免两台设备来回提交顺序变化。
    restore_order(&mut data, local);
    restore_order(&mut data, remote);
    Merge {
        data,
        conflicts: resolver.conflicts,
    }
}

struct Resolver {
    remote: bool,
    conflicts: Vec<String>,
}

fn applications(wheel: &Wheel) -> BTreeMap<String, (&str, &[Slot])> {
    wheel
        .apps
        .iter()
        .map(|(name, slots)| (name.to_lowercase(), (name.as_str(), slots.as_slice())))
        .collect()
}

fn slot_name(slot: Option<&Slot>) -> String {
    let Some(slot) = slot else {
        return "已删除".into();
    };
    let action = match &slot.action {
        Action::Shortcut(keys) => format!("按键 {keys:?}"),
        Action::Window(op) => format!("窗口 {op}"),
        Action::Browser(op) => format!("浏览器 {op}"),
        Action::EaClip(op) => format!("EaClip {op}"),
        Action::Notification => "通知".into(),
        Action::ShowSearch => "搜索".into(),
        Action::EditWheel => "编辑轮盘".into(),
    };
    format!("「{}」（{action}）", slot.label)
}

fn preview(slots: &[Slot]) -> String {
    let labels = slots
        .iter()
        .take(3)
        .map(|s| s.label.as_str())
        .collect::<Vec<_>>()
        .join("、");
    if labels.is_empty() {
        "已删除".into()
    } else {
        format!("{} 格（{labels}）", slots.len())
    }
}

impl Resolver {
    fn conflict(&mut self, path: &str, local: &str, remote: &str) -> bool {
        self.conflicts
            .push(format!("{path} · 本机{local} · 云端{remote}"));
        self.remote
    }

    fn wheels(&mut self, base: &Data, local: &Data, remote: &Data) -> Data {
        let mut wheels = BTreeMap::new();
        for id in local
            .wheels
            .keys()
            .chain(remote.wheels.keys())
            .collect::<BTreeSet<_>>()
        {
            let b = base.wheels.get(id);
            let l = local.wheels.get(id);
            let r = remote.wheels.get(id);
            let title = |w: Option<&Wheel>| {
                w.map_or_else(|| "已删除".to_owned(), |w| format!("「{}」", w.name))
            };
            let value = match (l, r) {
                (Some(left), Some(right)) => Some(self.wheel(id, b, left, right)),
                _ => merge_value(&b, &l, &r, || {
                    self.conflict(&format!("轮盘 {id}"), &title(l), &title(r))
                })
                .cloned(),
            };
            if let Some(wheel) = value {
                wheels.insert(id.clone(), wheel);
            }
        }
        if wheels.len() > MAX_WHEELS {
            self.conflicts
                .push("合并后超过 16 个轮盘，请选择要保留的轮盘列表。".into());
            let chosen = if self.remote { remote } else { local };
            wheels.retain(|id, _| chosen.wheels.contains_key(id));
        }
        Data { wheels }
    }

    fn wheel(&mut self, id: &str, base: Option<&Wheel>, local: &Wheel, remote: &Wheel) -> Wheel {
        let path = format!("轮盘「{}」({id})", local.name);
        let mut field = |label: &str, before: Option<&str>, left: &str, right: &str| {
            merge_value(&before, &Some(left), &Some(right), || {
                self.conflict(&format!("{path} {label}"), left, right)
            })
            .expect("两端都有值")
            .to_owned()
        };
        let name = field(
            "名称",
            base.map(|w| w.name.as_str()),
            &local.name,
            &remote.name,
        );
        let accent = field(
            "颜色",
            base.map(|w| w.accent.as_str()),
            &local.accent,
            &remote.accent,
        );
        let slots = self.layout(
            &format!("{path} / 通用"),
            base.map(|w| w.slots.as_slice()).unwrap_or_default(),
            &local.slots,
            &remote.slots,
        );
        let before = base.map(applications).unwrap_or_default();
        let left = applications(local);
        let right = applications(remote);
        let mut apps = BTreeMap::new();
        for key in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
            let b = before.get(key).copied();
            let l = left.get(key).copied();
            let r = right.get(key).copied();
            let target = format!("{path} / {key}");
            if let (Some((ln, ls)), Some((rn, rs))) = (l, r) {
                // 保留原进程名，不为旧配置补 .exe。两端仅大小写不同优先保留已上传的拼写。
                let app = if b.is_some_and(|(n, _)| n == rn) {
                    ln
                } else {
                    rn
                };
                let merged = self.layout(&target, b.map(|(_, s)| s).unwrap_or_default(), ls, rs);
                apps.insert(app.to_owned(), merged);
            } else if let Some((app, s)) = merge_value(&b, &l, &r, || {
                self.conflict(
                    &target,
                    &preview(l.map(|(_, s)| s).unwrap_or_default()),
                    &preview(r.map(|(_, s)| s).unwrap_or_default()),
                )
            }) {
                apps.insert(app.to_owned(), s.to_vec());
            }
        }
        if apps.len() > MAX_APPS {
            self.conflicts.push(format!(
                "{path} 合并后超过 32 个应用，请选择要保留的应用列表。"
            ));
            let chosen = if self.remote { right } else { left };
            apps.retain(|app, _| chosen.contains_key(&app.to_lowercase()));
        }
        Wheel {
            name,
            accent,
            slots,
            apps,
        }
    }

    fn layout(&mut self, path: &str, base: &[Slot], local: &[Slot], remote: &[Slot]) -> Vec<Slot> {
        if local == remote || local == base {
            return remote.to_vec();
        }
        if remote == base {
            return local.to_vec();
        }
        let explicit = |s: &[Slot]| s.first().and_then(position).is_some();
        if explicit(local) != explicit(remote)
            || (!base.is_empty() && explicit(base) != explicit(local))
        {
            return self.choose_layout(&format!("{path} 方位格式变化"), local, remote);
        }
        if !explicit(local) {
            // 旧布局增删会重排后续方位。没有固定方位时不猜测删除的是哪一格。
            if local.len() != remote.len() || (!base.is_empty() && base.len() != local.len()) {
                return self.choose_layout(&format!("{path} 槽位数量变化"), local, remote);
            }
            return local
                .iter()
                .zip(remote)
                .enumerate()
                .map(|(i, (l, r))| {
                    merge_value(&base.get(i), &Some(l), &Some(r), || {
                        self.conflict(
                            &format!("{path} 第 {} 格", i + 1),
                            &slot_name(Some(l)),
                            &slot_name(Some(r)),
                        )
                    })
                    .expect("旧布局的两端都有槽位")
                    .clone()
                })
                .collect();
        }
        let mut slots = Vec::new();
        for index in 0..3 {
            let ring = |s: &[Slot]| {
                s.iter()
                    .filter(|s| s.position.is_some_and(|p| p.ring == index))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            slots.extend(self.ring(
                &format!("{path} 第 {} 圈", index + 1),
                &ring(base),
                &ring(local),
                &ring(remote),
            ));
        }
        if slots.is_empty() {
            return self.choose_layout(&format!("{path} 合并后没有槽位"), local, remote);
        }
        slots
    }

    fn choose_layout(&mut self, path: &str, local: &[Slot], remote: &[Slot]) -> Vec<Slot> {
        if self.conflict(path, &preview(local), &preview(remote)) {
            remote.to_vec()
        } else {
            local.to_vec()
        }
    }

    fn ring(&mut self, path: &str, base: &[Slot], local: &[Slot], remote: &[Slot]) -> Vec<Slot> {
        if local == remote || local == base {
            return remote.to_vec();
        }
        if remote == base {
            return local.to_vec();
        }
        let geometry = |slots: &[Slot]| {
            slots
                .first()
                .and_then(|s| s.position)
                .map(|p| (p.sectors, p.half_step))
        };
        // 空圈没有几何设置。仅清空一圈时仍逐格处理删除，保留另一端独立新增的位置。
        let original = geometry(base);
        if geometry(local).or(original) != geometry(remote).or(original) {
            let describe = |s: &[Slot]| match geometry(s) {
                Some((count, half)) => {
                    let offset = if half { "偏移半格" } else { "无偏移" };
                    format!("{count} 区，{offset}，{}", preview(s))
                }
                None => "已删除".to_owned(),
            };
            return if self.conflict(
                &format!("{path} 分区或偏移变化"),
                &describe(local),
                &describe(remote),
            ) {
                remote.to_vec()
            } else {
                local.to_vec()
            };
        }
        let mut slots = Vec::new();
        for sector in 0..16 {
            let matches = |s: &&Slot| s.position.is_some_and(|p| p.sector == sector);
            let l = local.iter().find(matches);
            let r = remote.iter().find(matches);
            let mut b = base.iter().find(matches).cloned();
            // 两端对新几何已有共识，比较同方位的动作时只考虑标签和内容变化。
            if let Some(item) = &mut b {
                item.position = l.or(r).and_then(|slot| slot.position);
            }
            if let Some(slot) = merge_value(&b.as_ref(), &l, &r, || {
                self.conflict(
                    &format!("{path} 第 {} 格", sector + 1),
                    &slot_name(l),
                    &slot_name(r),
                )
            }) {
                slots.push(slot.clone());
            }
        }
        slots
    }
}
