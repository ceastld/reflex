//! 轮盘管理与执行协调；浮窗只提交选择，不在输入 Hook 内执行动作。
#[cfg(test)]
mod app_scene_tests;
mod application;
pub(super) mod chrome_links;
pub(super) mod chrome_picker;
mod configure;
mod edit_layout;
pub(super) mod history;
pub(super) mod layout_copy;
mod legacy_feedback;
pub(super) mod local_mode;
pub(crate) mod reopen;
pub(super) mod replacements;
mod trial;

use crate::{
    radial_wheel::RingGeometry,
    scenes::CompiledScenes,
    wheel_scenes::{scene_scope, WheelSlotKey},
    wheels::{WheelDefinition, WheelPosition, WheelSlot},
    window_action::{WindowAction, WindowOperation},
    ActionSpec, Activation, BackendCommand, Bounds, Context, HitSource, Page, RadialWheel,
    RawWindowHandle, ShortcutAction, WheelAccent, WheelActionRef, WheelRequest, Wheels,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, Workspace,
    WHEEL_SIZE,
};
pub(crate) use application::application_binding;
use application::application_scope;
use gpui::{prelude::*, px, size};
use omnitrigger_core::{DragEvent, DragPhase};
use raw_window_handle::HasWindowHandle;
use std::{collections::HashMap, time::Duration};

/// 先找名称和动作都保留的槽位，再处理改名。每轮先对齐原方位，再对应唯一的换位。
fn remap_wheel_layout(
    old: &[WheelSlot],
    new: &[WheelSlot],
    wheel: &WheelDefinition,
    process: Option<&str>,
    previous: &HashMap<WheelSlotKey, u64>,
    current: &mut HashMap<WheelSlotKey, u64>,
) {
    if old == new {
        for index in 0..old.len() {
            let key = WheelSlotKey::new(wheel, process, index);
            if let Some(id) = previous.get(&key) {
                current.insert(key, *id);
            }
        }
        return;
    }
    let cell = |slot: &WheelSlot, index: usize| {
        slot.position
            .map_or((0, index), |p| (p.ring, usize::from(p.sector)))
    };
    let mut mapping = vec![None; old.len()];
    let mut used = vec![false; new.len()];
    for check_label in [true, false] {
        let matches = |a: &WheelSlot, b: &WheelSlot| {
            a.scene == b.scene && a.action == b.action && (!check_label || a.label == b.label)
        };
        for (index, slot) in old.iter().enumerate() {
            if mapping[index].is_some() {
                continue;
            }
            let next = new.iter().enumerate().position(|(i, other)| {
                !used[i] && cell(other, i) == cell(slot, index) && matches(slot, other)
            });
            if let Some(next) = next {
                mapping[index] = Some(next);
                used[next] = true;
            }
        }
        for (index, slot) in old.iter().enumerate() {
            if mapping[index].is_some() {
                continue;
            }
            let mut candidates = new
                .iter()
                .enumerate()
                .filter(|(i, other)| !used[*i] && matches(slot, other));
            if let Some((next, _)) = candidates.next() {
                let ambiguous = candidates.next().is_some()
                    || old.iter().enumerate().any(|(i, other)| {
                        i != index && mapping[i].is_none() && matches(slot, other)
                    });
                if !ambiguous {
                    mapping[index] = Some(next);
                    used[next] = true;
                }
            }
        }
    }
    for (index, next) in mapping.into_iter().enumerate() {
        if let (Some(next), Some(id)) = (
            next,
            previous.get(&WheelSlotKey::new(wheel, process, index)),
        ) {
            current.insert(WheelSlotKey::new(wheel, process, next), *id);
        }
    }
}

fn remap_wheel_runtime_ids(old: &Wheels, new: &Wheels, ids: &mut HashMap<WheelSlotKey, u64>) {
    if ids.is_empty() || old == new {
        return;
    }
    let previous = std::mem::take(ids);
    for wheel in &new.wheels {
        let Some(before) = old.wheels.iter().find(|item| item.id == wheel.id) else {
            continue;
        };
        remap_wheel_layout(&before.slots, &wheel.slots, wheel, None, &previous, ids);
        for app in &wheel.app_overrides {
            if let Some(old_app) = before.override_for_process(Some(&app.process)) {
                remap_wheel_layout(
                    &old_app.slots,
                    &app.slots,
                    wheel,
                    Some(&app.process),
                    &previous,
                    ids,
                );
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct ActiveWheel {
    trial: Option<trial::TrialView>,
    local: Option<local_mode::Projection>,
    definition: WheelDefinition,
    application: Option<String>,
    runtime_ids: Vec<u64>,
    outside_chrome: bool,
    file_selection: bool,
}

/// 快拖可在首帧前松开。布局识别失败时不能把通用格当成用户已看过的选择。
fn wheel_layout_process(
    wheel: &WheelDefinition,
    dragging: bool,
    context: Result<String, String>,
) -> Result<Option<String>, &'static str> {
    match context {
        Ok(process) => Ok(Some(process)),
        Err(_) if dragging && !wheel.app_overrides.is_empty() => {
            Err("无法识别前台应用，已取消快拖。请回到原窗口重试。")
        }
        Err(_) => Ok(None),
    }
}

impl ActiveWheel {
    fn for_target(
        wheel: &WheelDefinition,
        scenes: &crate::scenes::CompiledScenes,
        process: Option<&str>,
        context: crate::wheel_scenes::TargetContext<'_>,
        ids: &mut std::collections::HashMap<crate::wheel_scenes::WheelSlotKey, u64>,
        triggers: &mut crate::service::TriggerService,
    ) -> Result<Self, crate::service::TriggerError> {
        use std::collections::hash_map::Entry;
        let (definition, keys) =
            crate::wheel_scenes::resolve_for_target(wheel, scenes, process, context);
        let application = keys.first().and_then(|k| k.application.clone());
        let mut runtime_ids = Vec::with_capacity(keys.len());
        for key in keys {
            let id = match ids.entry(key) {
                Entry::Occupied(slot) => *slot.get(),
                Entry::Vacant(slot) => *slot.insert(triggers.allocate_id()?),
            };
            runtime_ids.push(id);
        }
        let outside_chrome = process.is_some_and(chrome_links::is_other_app)
            || context.process.is_some_and(chrome_links::is_other_app)
            || matches!(
                context.role,
                omnitrigger_core::WindowRole::Desktop | omnitrigger_core::WindowRole::Taskbar
            );
        let file_selection = context
            .process
            .is_some_and(|p| p.eq_ignore_ascii_case("explorer.exe"))
            && chrome_links::file_layout(process, context.role);
        Ok(Self {
            trial: None,
            local: None,
            definition,
            application,
            runtime_ids,
            outside_chrome,
            file_selection,
        })
    }

    fn target_error(&self, slot: &WheelSlot) -> Option<&'static str> {
        if let Some(reason) = self.local.as_ref().and_then(|policy| policy.blocked(slot)) {
            return Some(reason);
        }
        if !self.file_selection && chrome_links::needs_file_selection(&slot.action) {
            return Some(chrome_links::FILES_ONLY);
        }
        (self.outside_chrome && chrome_links::needs_chrome_page(&slot.action))
            .then_some("请在 Chrome 普通网页中使用此动作。")
    }

    fn selection(&self, index: usize) -> Result<(u64, String, WheelSlot), &'static str> {
        let missing = "这个轮盘格子已不存在。";
        let slot = self.definition.slots.get(index).ok_or(missing)?;
        if let Some(reason) = self.trial_blocked(index, slot) {
            return Err(reason);
        }
        // 快拖结束可能早于首帧绘制，不能只依赖浮窗的禁用状态。
        if let Some(reason) = self.target_error(slot) {
            return Err(reason);
        }
        Ok((
            *self.runtime_ids.get(index).ok_or(missing)?,
            self.definition.name.clone(),
            slot.clone(),
        ))
    }
}

pub(super) struct DragWheelSession {
    session: u64,
    binding_id: u64,
    wheel: ActiveWheel,
    origin: (i32, i32),
    cancel_radius_px: u32,
    scale: f32,
    target: omnitrigger_windows::ShortcutTarget,
}

#[derive(Clone, Copy)]
struct DragPlacement {
    origin: (i32, i32),
    position: (i32, i32),
    cancel_radius_px: u32,
    scale: f32,
}

fn wheel_window_options(bounds: Bounds<gpui::Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        is_movable: false,
        // 仅关闭 focus 仍可能在创建时短暂抢走前台，导致 Hook 取消本次拖拽。
        // 首次显示也必须等原生窗口设置好不激活样式，再按触发点定位。
        focus: false,
        show: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("OmniTrigger.Wheel".into()),
        ..Default::default()
    }
}

pub(super) const RING_NAMES: [&str; 3] = ["内圈", "中圈", "外圈"];

/// 顶部显示与“更改”使用同一条绑定。全都停用时仍可打开原绑定修改。
pub(super) fn wheel_binding<'a>(
    bindings: &'a [crate::settings::Binding],
    wheel_id: &str,
) -> Option<&'a crate::settings::Binding> {
    bindings.iter().filter(|binding| {
        matches!(&binding.action, ActionSpec::ShowWheel(reference) if reference.wheel_id == wheel_id)
    }).min_by_key(|binding| !binding.enabled)
}

#[derive(Default)]
pub(super) struct WheelPreview {
    pub(super) selected: Option<(u8, u8)>,
}

impl WheelPreview {
    pub(super) fn selected_slot<'a>(&self, view: &'a WheelDefinition) -> Option<&'a WheelSlot> {
        let (ring, sector) = self.selected?;
        slot_at(view, ring, sector).map(|index| &view.slots[index])
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PreviewAction {
    Describe,
    Notification,
    BrowseHistory,
}

/// 编辑器没有外部目标。这里只演示提示和本档浏览，其他动作均留给实际触发。
fn preview_action(
    action: &ActionSpec,
    catalog: &omnitrigger_actions::PackageCatalog,
) -> PreviewAction {
    match action {
        ActionSpec::Notification => PreviewAction::Notification,
        ActionSpec::Invoke(call)
            if matches!(
                crate::action_packages::clipboard_route(true, call, catalog),
                Ok(crate::action_packages::ClipboardRoute::WorkspaceHistory)
            ) =>
        {
            PreviewAction::BrowseHistory
        }
        _ => PreviewAction::Describe,
    }
}

/// 尚无动作的圈首次放入槽位时使用的方向数。
const DEFAULT_SECTORS: u8 = 8;

/// 格子面板中的常用动作，点一下即放入。
pub(super) enum Preset {
    Keys(&'static str),
    Window(WindowOperation),
    SearchSelection,
    OpenSelection,
    EditWheel,
}

pub(super) const WHEEL_PRESETS: [(&str, Preset); 15] = [
    ("复制", Preset::Keys("Ctrl+C")),
    ("粘贴", Preset::Keys("Ctrl+V")),
    ("撤销", Preset::Keys("Ctrl+Z")),
    ("全选", Preset::Keys("Ctrl+A")),
    ("关闭标签", Preset::Keys("Ctrl+W")),
    ("新标签", Preset::Keys("Ctrl+T")),
    ("后退", Preset::Keys("Alt+Left")),
    ("前进", Preset::Keys("Alt+Right")),
    ("截图", Preset::Keys("Win+Shift+S")),
    ("最小化", Preset::Window(WindowOperation::Minimize)),
    (
        "最大化 / 恢复",
        Preset::Window(WindowOperation::ToggleMaximize),
    ),
    ("关闭窗口", Preset::Window(WindowOperation::Close)),
    ("搜索选中", Preset::SearchSelection),
    ("打开选中网址", Preset::OpenSelection),
    ("编辑轮盘", Preset::EditWheel),
];

pub(super) fn preset_action(preset: &Preset) -> ActionSpec {
    use crate::selection_actions::SelectionAction;
    match preset {
        Preset::Keys(keys) => {
            ActionSpec::SendShortcut(ShortcutAction::parse(keys).expect("常用快捷键可以解析"))
        }
        Preset::Window(operation) => ActionSpec::Window(WindowAction {
            operation: *operation,
        }),
        Preset::SearchSelection => ActionSpec::Selection(SelectionAction::search()),
        Preset::OpenSelection => ActionSpec::Selection(SelectionAction::OpenLinks {}),
        Preset::EditWheel => ActionSpec::EditWheel {},
    }
}

/// 从上方开始顺时针排列。右侧前进、左侧后退，不需要安装浏览器扩展。
fn browser_slots() -> Vec<WheelSlot> {
    [
        ("新标签", "Ctrl+T"),
        ("前进", "Alt+Right"),
        ("关闭标签", "Ctrl+W"),
        ("后退", "Alt+Left"),
    ]
    .into_iter()
    .map(|(label, keys)| WheelSlot {
        label: label.into(),
        action: preset_action(&Preset::Keys(keys)),
        position: None,
        scene: None,
    })
    .collect()
}

/// 圈的方向数与半格偏移由该圈已有槽位决定；空圈返回 `None`。
pub(super) fn ring_geometry(wheel: &WheelDefinition, ring: u8) -> Option<(u8, bool)> {
    wheel
        .slots
        .iter()
        .filter_map(|slot| slot.position)
        .find(|position| position.ring == ring)
        .map(|position| (position.sectors, position.half_step))
}

/// 三圈的显示几何；空圈按默认方向数显示可放置的空格。
pub(super) fn view_geometry(view: &WheelDefinition) -> RingGeometry {
    std::array::from_fn(|ring| ring_geometry(view, ring as u8).unwrap_or((DEFAULT_SECTORS, false)))
}

/// 允许保留仍可编辑的空格；缩减格数后已经消失的方位不应打开添加面板。
fn retained_cell(view: &WheelDefinition, cell: Option<(u8, u8)>) -> Option<(u8, u8)> {
    cell.filter(|&(ring, sector)| {
        view_geometry(view)
            .get(usize::from(ring))
            .is_some_and(|(sectors, _)| sector < *sectors)
    })
}

/// 返回占用该方位的槽位序号。
pub(super) fn slot_at(wheel: &WheelDefinition, ring: u8, sector: u8) -> Option<usize> {
    wheel.slots.iter().position(|slot| {
        slot.position
            .is_some_and(|position| position.ring == ring && position.sector == sector)
    })
}

/// 运行时先确定应用布局，再解析该布局里的场景。编辑器保留相同的两级身份。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WheelScope {
    App(String),
    Scene(String),
    AppScene { process: String, name: String },
}

impl WheelScope {
    pub(super) fn process(&self) -> Option<&str> {
        match self {
            Self::App(process) | Self::AppScene { process, .. } => Some(process),
            Self::Scene(_) => None,
        }
    }

    pub(super) fn scene(&self) -> Option<&str> {
        match self {
            Self::Scene(name) | Self::AppScene { name, .. } => Some(name),
            Self::App(_) => None,
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::App(process) => process.clone(),
            Self::Scene(name) => format!("场景 {name}"),
            Self::AppScene { process, name } => format!("{process} · 场景 {name}"),
        }
    }
}

/// 标准 Windows 外壳里，桌面走独立布局，任务栏与资源管理器可共用一套布局。
fn application_contexts(
    process: &str,
) -> impl Iterator<Item = (&str, omnitrigger_core::WindowRole)> {
    use omnitrigger_core::WindowRole;
    let primary = if process.eq_ignore_ascii_case("@desktop") {
        ("explorer.exe", WindowRole::Desktop)
    } else {
        (process, WindowRole::Application)
    };
    std::iter::once(primary).chain(
        process
            .eq_ignore_ascii_case("explorer.exe")
            .then_some((process, WindowRole::Taskbar)),
    )
}

/// 编辑器只为可能命中此应用的前台场景提供新增入口。已保存的场景格仍可打开修复。
pub(super) fn application_scene_matches(
    scenes: &CompiledScenes,
    process: &str,
    name: &str,
) -> bool {
    scene_scope(scenes, name).is_ok_and(|scene| {
        application_contexts(process).any(|(app, role)| scene.matches(Some(app), role))
    })
}

fn shared(slots: &[WheelSlot]) -> Vec<WheelSlot> {
    slots
        .iter()
        .filter(|slot| slot.scene.is_none())
        .cloned()
        .collect()
}

fn same_cell(left: &WheelSlot, right: &WheelSlot) -> bool {
    left.position
        .zip(right.position)
        .is_some_and(|(left, right)| (left.ring, left.sector) == (right.ring, right.sector))
}

/// 编辑视图会筛选和重排槽位；用所选方位和所属场景找到原配置里的动作。
fn editor_slot_key(
    wheel: &WheelDefinition,
    scope: Option<&WheelScope>,
    slot: &WheelSlot,
) -> Option<crate::wheel_scenes::WheelSlotKey> {
    let application = match scope.and_then(WheelScope::process) {
        Some(process) => Some(wheel.override_for_process(Some(process))?),
        None => None,
    };
    let slots = application.map_or(wheel.slots.as_slice(), |app| app.slots.as_slice());
    let position = slot.position?;
    let index = if slots.first()?.position.is_none() {
        // 均分布局在编辑器中按原顺序显示在内圈。
        usize::from(position.sector)
    } else {
        slots
            .iter()
            .position(|source| source.scene == slot.scene && same_cell(source, slot))?
    };
    slots.get(index)?;
    Some(crate::wheel_scenes::WheelSlotKey::new(
        wheel,
        application.map(|app| app.process.as_str()),
        index,
    ))
}

fn wheel_slot_view_location(
    wheel: &WheelDefinition,
    key: &WheelSlotKey,
    label: &str,
    scenes: &CompiledScenes,
) -> Option<(Option<WheelScope>, (u8, u8))> {
    let (slot, scope) = if let Some(process) = key.application.as_deref() {
        let application = wheel.override_for_process(Some(process))?;
        let slot = application.slots.get(key.source_index)?;
        let process = application.process.clone();
        let scope = match &slot.scene {
            Some(name) => WheelScope::AppScene {
                process,
                name: name.clone(),
            },
            None => WheelScope::App(process),
        };
        (slot, Some(scope))
    } else {
        let slot = wheel.slots.get(key.source_index)?;
        (slot, slot.scene.clone().map(WheelScope::Scene))
    };
    if slot.label != label {
        return None;
    }
    let view = scope_view(wheel, scope.as_ref(), scenes);
    let target = if slot.position.is_some() {
        view.slots
            .iter()
            .find(|candidate| candidate.scene == slot.scene && same_cell(candidate, slot))?
    } else {
        view.slots.get(key.source_index)?
    };
    let position = target.position?;
    Some((scope, (position.ring, position.sector)))
}

/// 编辑时取出一组槽位，均分布局转为方位布局：
/// 先取出所属布局，再叠加本场景的槽位和必然同时命中的沿用格。
pub(super) fn scope_view(
    wheel: &WheelDefinition,
    scope: Option<&WheelScope>,
    scenes: &CompiledScenes,
) -> WheelDefinition {
    let mut view = wheel.clone();
    view.app_overrides.clear();
    let slots: &[WheelSlot] = match scope.and_then(WheelScope::process) {
        Some(process) => wheel
            .override_for_process(Some(process))
            .map_or(&[], |app| &app.slots),
        None => &wheel.slots,
    };
    view.slots = shared(slots);
    if let Some(name) = scope.and_then(WheelScope::scene) {
        convert_to_positions(&mut view);
        let this = scene_scope(scenes, name).ok();
        // 例如“浏览器”场景本身不包含“仅 Chrome”这一限制，但在 Chrome 布局内两者必然同时生效。
        let contexts: Vec<_> = scope
            .and_then(WheelScope::process)
            .into_iter()
            .flat_map(application_contexts)
            .filter(|&(app, role)| this.as_ref().is_some_and(|s| s.matches(Some(app), role)))
            .collect();
        let mut inherited: Vec<(u8, WheelSlot)> =
            view.slots.drain(..).map(|slot| (0, slot)).collect();
        for slot in slots {
            let Some(other) = slot.scene.as_deref().filter(|other| *other != name) else {
                continue;
            };
            if let (Some(this), Ok(scope)) = (&this, scene_scope(scenes, other)) {
                let applies = if contexts.is_empty() {
                    this.implies(&scope)
                } else {
                    contexts
                        .iter()
                        .all(|&(app, role)| scope.matches(Some(app), role))
                };
                if applies {
                    inherited.push((scope.specificity(), slot.clone()));
                }
            }
        }
        let own: Vec<WheelSlot> = slots
            .iter()
            .filter(|slot| slot.scene.as_deref() == Some(name))
            .cloned()
            .collect();
        for (index, (specificity, slot)) in inherited.iter().enumerate() {
            let covered = own.iter().any(|scene| same_cell(scene, slot))
                || inherited
                    .iter()
                    .enumerate()
                    .any(|(other, (better, rival))| {
                        other != index
                            && same_cell(rival, slot)
                            && (better > specificity || (better == specificity && other < index))
                    });
            if !covered {
                view.slots.push(slot.clone());
            }
        }
        view.slots.extend(own);
    }
    convert_to_positions(&mut view);
    view
}

/// 通用槽位改动后，同组中引用场景的槽位保留原样，并沿用所在圈的新格数与半格偏移。
fn merge_shared(view: Vec<WheelSlot>, previous: &[WheelSlot]) -> Result<Vec<WheelSlot>, String> {
    let mut slots = view;
    let shared_count = slots.len();
    for slot in previous.iter().filter(|slot| slot.scene.is_some()) {
        let mut slot = slot.clone();
        if let Some(position) = slot.position.as_mut() {
            let ring = usize::from(position.ring);
            if let Some((sectors, half_step)) = slots[..shared_count]
                .iter()
                .filter_map(|slot| slot.position)
                .find(|other| other.ring == position.ring)
                .map(|other| (other.sectors, other.half_step))
            {
                if position.sector >= sectors {
                    return Err(format!(
                        "场景 {} 在{}第 {} 格还有专属动作，先把它移走再减少格数。",
                        slot.scene.as_deref().unwrap_or_default(),
                        RING_NAMES[ring],
                        position.sector + 1
                    ));
                }
                position.sectors = sectors;
                position.half_step = half_step;
            }
        }
        slots.push(slot);
    }
    Ok(slots)
}

/// 把编辑后的槽位写回对应的布局。场景视图中改动通用槽位时复制为场景专属槽位；
/// 删除或移走沿用格、调整格数需回到所属布局。
pub(super) fn store_view(
    wheel: &mut WheelDefinition,
    scope: Option<&WheelScope>,
    view: WheelDefinition,
    scenes: &CompiledScenes,
) -> Result<(), String> {
    let scene = scope.and_then(WheelScope::scene);
    let before = scene.map(|_| scope_view(wheel, scope, scenes));
    let slots = match scope.and_then(WheelScope::process) {
        Some(process) => {
            &mut wheel
                .app_overrides
                .iter_mut()
                .find(|app| app.process == process)
                .ok_or("这个应用的专用布局已不存在。")?
                .slots
        }
        None => &mut wheel.slots,
    };
    if let (Some(name), Some(before)) = (scene, before) {
        for ring in 0..3 {
            if let (Some(old), Some(new)) =
                (ring_geometry(&before, ring), ring_geometry(&view, ring))
            {
                if old != new {
                    return Err("格数与半格偏移请在所属布局中调整。".into());
                }
            }
        }
        let mine = |slot: &WheelSlot| slot.scene.as_deref() == Some(name);
        let inherited: Vec<&WheelSlot> = before.slots.iter().filter(|slot| !mine(slot)).collect();
        if inherited
            .iter()
            .any(|slot| !view.slots.iter().any(|other| same_cell(slot, other)))
        {
            return Err(
                    "沿用的动作（通用或其他场景）只能在其所属范围中删除或移动；在此场景中可以替换为专属动作。"
                        .into(),
                );
        }
        let mut own: Vec<_> = view
            .slots
            .into_iter()
            .filter_map(|slot| {
                let unchanged = !mine(&slot) && inherited.iter().any(|original| **original == slot);
                (!unchanged).then(|| WheelSlot {
                    scene: Some(name.to_owned()),
                    ..slot
                })
            })
            .collect();
        position_slots(slots);
        // 保留交错存放的其他场景格，新增覆盖追加在末尾。
        slots.retain_mut(|slot| {
            if !mine(slot) {
                return true;
            }
            if let Some(index) = own.iter().position(|next| same_cell(slot, next)) {
                *slot = own.remove(index);
                true
            } else {
                false
            }
        });
        slots.extend(own);
    } else {
        *slots = merge_shared(view.slots, slots)?;
    }
    Ok(())
}

/// 在格子上放入动作：已有动作时替换名称与动作，空格新增槽位并沿用该圈几何。
pub(super) fn put_action(
    view: &mut WheelDefinition,
    (ring, sector): (u8, u8),
    label: String,
    action: ActionSpec,
) -> Result<(), String> {
    if let Some(slot) = slot_at(view, ring, sector) {
        view.slots[slot].label = label;
        view.slots[slot].action = action;
        return Ok(());
    }
    if view.slots.len() >= 48 {
        return Err("每组轮盘最多放 48 个动作。".into());
    }
    let (sectors, half_step) = ring_geometry(view, ring).unwrap_or((DEFAULT_SECTORS, false));
    if sector >= sectors {
        return Err("这个格子已不存在，请重新选择。".into());
    }
    view.slots.push(WheelSlot {
        label,
        action,
        position: Some(WheelPosition {
            ring,
            sector,
            sectors,
            half_step,
        }),
        scene: None,
    });
    Ok(())
}

/// 移除格子上的动作；每组至少保留一个动作。
pub(super) fn remove_at(
    view: &mut WheelDefinition,
    (ring, sector): (u8, u8),
) -> Result<(), String> {
    let slot = slot_at(view, ring, sector).ok_or("这个格子是空的。")?;
    if view.slots.len() <= 1 && view.slots[slot].scene.is_none() {
        return Err("轮盘至少保留一个动作。".into());
    }
    view.slots.remove(slot);
    Ok(())
}

/// 把槽位移到指定圈与方向；目标方向已有动作时两者互换，空圈按默认 8 个方向启用。
pub(super) fn place_slot(
    wheel: &mut WheelDefinition,
    slot: usize,
    ring: u8,
    sector: u8,
) -> Result<(), String> {
    let current = wheel
        .slots
        .get(slot)
        .and_then(|entry| entry.position)
        .ok_or("要移动的动作已不存在。")?;
    let (sectors, half_step) = ring_geometry(wheel, ring).unwrap_or((DEFAULT_SECTORS, false));
    if sector >= sectors {
        return Err("这个格子已不存在，请重新选择。".into());
    }
    match slot_at(wheel, ring, sector) {
        Some(other) if other == slot => return Ok(()),
        Some(other) => wheel.slots[other].position = Some(current),
        None => {}
    }
    wheel.slots[slot].position = Some(WheelPosition {
        ring,
        sector,
        sectors,
        half_step,
    });
    Ok(())
}

/// 调整整圈的方向数与半格偏移；已有动作会超出新方向数时拒绝，不替用户挪动布局。
pub(super) fn set_ring_layout(
    wheel: &mut WheelDefinition,
    ring: u8,
    sectors: u8,
    half_step: bool,
) -> Result<(), String> {
    let name = RING_NAMES.get(usize::from(ring)).ok_or("圈号应为 0–2。")?;
    if !(1..=16).contains(&sectors) {
        return Err("每圈格数应为 1–16。".into());
    }
    if wheel
        .slots
        .iter()
        .filter_map(|slot| slot.position)
        .any(|position| position.ring == ring && position.sector >= sectors)
    {
        return Err(format!("{name}最后几格还有动作，先把它们移走再减少格数。"));
    }
    for position in wheel
        .slots
        .iter_mut()
        .filter_map(|slot| slot.position.as_mut())
        .filter(|position| position.ring == ring)
    {
        position.sectors = sectors;
        position.half_step = half_step;
    }
    Ok(())
}

/// 均分布局转为内圈方位布局，方向与原均分位置一致；此后删除槽位不再重排其他动作。
pub(super) fn convert_to_positions(wheel: &mut WheelDefinition) {
    position_slots(&mut wheel.slots);
}

pub(super) fn position_slots(slots: &mut [WheelSlot]) {
    if slots.iter().any(|slot| slot.position.is_some()) {
        return;
    }
    let sectors = slots.len() as u8;
    for (index, slot) in slots.iter_mut().enumerate() {
        slot.position = Some(WheelPosition {
            ring: 0,
            sector: index as u8,
            sectors,
            half_step: false,
        });
    }
}

/// 缺失的轮盘仍可能有呼出绑定，复用其标识会让旧绑定指向新轮盘。
fn next_wheel_number(
    wheels: &Wheels,
    bindings: &[crate::settings::Binding],
) -> Result<usize, String> {
    if wheels.wheels.len() >= 16 {
        return Err("最多可配置 16 个轮盘。".into());
    }
    let reserved: std::collections::HashSet<_> = wheels
        .wheels
        .iter()
        .map(|wheel| wheel.id.as_str())
        .chain(crate::settings::wheel_references(bindings).map(|(_, id)| id))
        .collect();
    (1..=reserved.len() + 1)
        .find(|number| !reserved.contains(format!("orbit-{number}").as_str()))
        .ok_or_else(|| "无法分配新的轮盘标识。".into())
}

pub(super) fn filtered_identity(
    wheels: &Wheels,
    bindings: &[crate::settings::Binding],
    name: &str,
) -> Result<(String, String), String> {
    use unicode_segmentation::UnicodeSegmentation;
    let number = next_wheel_number(wheels, bindings)?;
    for copy in 1..=wheels.wheels.len() + 1 {
        let suffix = if copy == 1 {
            " · 精简".to_owned()
        } else {
            format!(" · 精简 {copy}")
        };
        // 名称按字符数校验，截取时还要保留完整的组合字符和表情。
        let mut length = suffix.chars().count();
        let mut prefix = String::new();
        for grapheme in name.trim().graphemes(true) {
            length += grapheme.chars().count();
            if length > 30 {
                break;
            }
            prefix.push_str(grapheme);
        }
        if prefix.is_empty() {
            prefix.push_str("轮盘");
        }
        let candidate = format!("{}{suffix}", prefix.trim_end());
        if !wheels
            .wheels
            .iter()
            .any(|wheel| wheel.name.trim() == candidate)
        {
            return Ok((format!("orbit-{number}"), candidate));
        }
    }
    Err("无法为精简轮盘生成名称。".into())
}

enum SaveCheck {
    Standard,
    Candidates,
    LayoutCopy,
}

impl Workspace {
    fn selected_wheel_index(&self) -> Option<usize> {
        self.wheel_selected
            .as_ref()
            .and_then(|id| self.wheels.wheels.iter().position(|wheel| &wheel.id == id))
    }

    pub(super) fn selected_wheel_runtime_id(&self) -> Option<u64> {
        let definition = self.wheels.wheels.get(self.selected_wheel_index()?)?;
        let view = self.wheel_view()?;
        let slot = view.slots.get(self.wheel_slot_selected?)?;
        let key = editor_slot_key(definition, self.wheel_scope_for(definition).as_ref(), slot)?;
        self.wheel_runtime_ids.get(&key).copied()
    }

    fn commit_wheels(&mut self, proposed: Wheels, cx: &mut Context<Self>) -> bool {
        self.commit_wheel_edit(proposed, SaveCheck::Standard, cx)
    }

    fn commit_replacements(
        &mut self,
        proposed: Wheels,
        check_bindings: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let check = if check_bindings {
            SaveCheck::Candidates
        } else {
            SaveCheck::Standard
        };
        self.commit_wheel_edit(proposed, check, cx)
    }

    fn commit_wheel_edit(
        &mut self,
        proposed: Wheels,
        check: SaveCheck,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(error) = &self.wheels_error {
            self.error = Some(format!("原轮盘配置不可用，请先修复文件：{error}"));
            cx.notify();
            return false;
        }
        if let Err(error) = self.check_wheel_scenes(&proposed) {
            self.error = Some(error);
            cx.notify();
            return false;
        }
        let path = crate::settings::path();
        let result = match check {
            SaveCheck::LayoutCopy => proposed.save_layout_copy(
                &path,
                &self.wheels,
                &self.wheel_scenes,
                self.triggers.bindings(),
            ),
            SaveCheck::Candidates => proposed.save_changes_checked(
                &path,
                &self.wheels,
                &self.wheel_scenes,
                Some(self.triggers.bindings()),
            ),
            SaveCheck::Standard => proposed.save_changes(&path, &self.wheels, &self.wheel_scenes),
        };
        match result {
            Ok(()) => {
                self.replace_wheels(proposed, cx);
                self.sync_bindings();
                self.status = "轮盘已保存。".into();
                cx.notify();
                true
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                false
            }
        }
    }

    /// 槽位引用的场景须在 bindings.json 中定义且只限定前台应用；场景读取失败时说明原因。
    fn check_wheel_scenes(&self, wheels: &Wheels) -> Result<(), String> {
        for wheel in &wheels.wheels {
            crate::wheel_scenes::check_wheel(wheel, &self.wheel_scenes).map_err(|error| {
                let reason = match &self.wheel_scenes_error {
                    Some(load) => format!("（场景定义读取失败：{load}）"),
                    None => String::new(),
                };
                format!("轮盘“{}”：{error}{reason}", wheel.name)
            })?;
        }
        Ok(())
    }

    pub(super) fn replace_wheels(&mut self, wheels: Wheels, cx: &mut Context<Self>) {
        self.clear_wheel_trial();
        let changed = self.wheels != wheels;
        if changed {
            self.wheel_layout_revision = self.wheel_layout_revision.wrapping_add(1);
            self.forget_wheel_undo();
        }
        self.chrome_picker = None;
        self.wheel_history_change = None;
        self.wheel_reset_pending = None;
        self.wheel_layout_copy = None;
        self.hide_wheel(cx);
        self.wheel_preview = None;
        remap_wheel_runtime_ids(&self.wheels, &wheels, &mut self.wheel_runtime_ids);
        self.wheels = wheels;
        self.wheels_error = None;
        if changed && self.page == Page::Home {
            self.refresh_local_routes();
        }
        self.error = None;
    }

    /// 按同一批磁盘配置刷新轮盘及其呼出热键，只有成功后才恢复编辑位置。
    pub(super) fn reload_wheels(&mut self, cx: &mut Context<Self>) {
        if self.recording {
            return;
        }
        let selected = self.wheel_selected.clone();
        let scope = self.wheel_scope.clone();
        let cell = self.wheel_cell;
        match self.reload_wheel_and_binding_snapshot(cx) {
            Ok(()) => {
                if let Some(wheel) = self
                    .wheels
                    .wheels
                    .iter()
                    .find(|wheel| Some(&wheel.id) == selected.as_ref())
                {
                    let kept_scope = scope
                        .as_ref()
                        .is_none_or(|scope| self.wheel_scope_choices(wheel).contains(scope));
                    let id = wheel.id.clone();
                    self.select_wheel(id, cx);
                    if kept_scope {
                        self.wheel_scope = scope;
                        self.wheel_cell = self
                            .wheel_view()
                            .and_then(|view| retained_cell(&view, cell));
                        self.load_wheel_cell(cx);
                    }
                } else if let Some(first) = self.wheels.wheels.first() {
                    self.select_wheel(first.id.clone(), cx);
                } else {
                    self.wheel_selected = None;
                    self.wheel_scope = None;
                    self.wheel_cell = None;
                    self.wheel_hover = None;
                    self.wheel_moving = false;
                    self.wheel_replacing = false;
                    self.wheel_scope_open = false;
                    self.wheel_source_binding = None;
                    self.load_wheel_cell(cx);
                }
                self.status = "已重新载入轮盘和热键配置。".into();
            }
            // 热键草稿冲突已有可操作的横幅，显式重新载入后会清除。
            Err(error) if self.binding_reload_notice.as_ref() == Some(&error) => {}
            Err(error) => {
                if self.wheels_error.is_some() {
                    self.wheels_error = Some(error.clone());
                }
                self.error = Some(format!("重新载入失败，仍使用当前轮盘：{error}"));
            }
        }
        cx.notify();
    }

    /// 用系统中 .json 的默认程序打开轮盘配置，未关联程序时改用记事本；修改后需重新载入。
    pub(super) fn open_wheels_file(&mut self, cx: &mut Context<Self>) {
        let path = crate::settings::path().with_file_name("wheels.json");
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Err(error) = self.wheels.prepare_file(&crate::settings::path()) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        let target = path.to_string_lossy().into_owned();
        std::thread::spawn(move || {
            if omnitrigger_windows::open_target(&target).is_err() {
                let _ = std::process::Command::new("notepad.exe")
                    .arg(&target)
                    .spawn();
            }
        });
        self.status = "已打开 wheels.json，保存文件后点击“重新载入”。".into();
        cx.notify();
    }

    /// 编辑器可选的范围：旧版应用覆盖，以及只限定前台应用的场景和槽位已引用的场景。
    pub(super) fn wheel_scope_choices(&self, wheel: &WheelDefinition) -> Vec<WheelScope> {
        let mut scenes: Vec<String> = self
            .wheel_scenes
            .iter()
            .filter(|(_, scene)| scene.pointer.is_global() && !scene.foreground.is_global())
            .map(|(name, _)| name.to_string())
            .collect();
        for name in wheel.slots.iter().filter_map(|slot| slot.scene.as_ref()) {
            if !scenes.contains(name) {
                scenes.push(name.clone());
            }
        }
        let mut choices = Vec::new();
        let selected = self.wheel_scope.as_ref().and_then(WheelScope::process);
        for app in &wheel.app_overrides {
            choices.push(WheelScope::App(app.process.clone()));
            // 已有格始终可定位。只为当前应用列出可新建覆盖的场景，避免展开全部组合。
            let mut names: std::collections::BTreeSet<_> = app
                .slots
                .iter()
                .filter_map(|slot| slot.scene.as_deref())
                .collect();
            if selected == Some(app.process.as_str()) {
                names.extend(scenes.iter().map(String::as_str).filter(|name| {
                    application_scene_matches(&self.wheel_scenes, &app.process, name)
                }));
            }
            choices.extend(names.into_iter().map(|name| WheelScope::AppScene {
                process: app.process.clone(),
                name: name.to_owned(),
            }));
        }
        choices.extend(scenes.into_iter().map(WheelScope::Scene));
        choices
    }

    /// 当前编辑的范围；所选应用或场景已不可选时回到通用布局。
    pub(super) fn wheel_scope_for(&self, wheel: &WheelDefinition) -> Option<WheelScope> {
        self.wheel_scope
            .clone()
            .filter(|scope| self.wheel_scope_choices(wheel).contains(scope))
    }

    /// 选中轮盘在当前范围下的槽位，均分布局已转为方位布局。
    pub(super) fn wheel_view(&self) -> Option<WheelDefinition> {
        let wheel = self.wheels.wheels.get(self.selected_wheel_index()?)?;
        Some(scope_view(
            wheel,
            self.wheel_scope_for(wheel).as_ref(),
            &self.wheel_scenes,
        ))
    }

    /// 修改当前范围的槽位并立即保存；成功后按选中格子刷新面板。
    fn edit_wheel_view(
        &mut self,
        status: impl Into<String>,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut WheelDefinition) -> Result<(), String>,
    ) -> bool {
        let Some(index) = self.selected_wheel_index() else {
            return false;
        };
        let mut proposed = self.wheels.clone();
        let wheel = &mut proposed.wheels[index];
        let scope = self.wheel_scope_for(wheel);
        if scope != self.wheel_scope {
            self.error = Some("轮盘的应用或场景已变化，请重新选择范围。".into());
            cx.notify();
            return false;
        }
        let mut view = scope_view(wheel, scope.as_ref(), &self.wheel_scenes);
        if let Err(error) = edit(&mut view)
            .and_then(|()| store_view(wheel, scope.as_ref(), view, &self.wheel_scenes))
        {
            self.error = Some(error);
            cx.notify();
            return false;
        }
        if !self.commit_wheels(proposed, cx) {
            return false;
        }
        self.status = status.into();
        self.load_wheel_cell(cx);
        true
    }

    /// 按选中格子同步槽位序号与面板输入。
    fn load_wheel_cell(&mut self, cx: &mut Context<Self>) {
        self.chrome_picker = None;
        self.wheel_history_change = None;
        self.wheel_reset_pending = None;
        self.wheel_replacements = None;
        self.wheel_layout_copy = None;
        self.process_picker.close(cx);
        let slot = self
            .wheel_view()
            .zip(self.wheel_cell)
            .and_then(|(view, (ring, sector))| {
                slot_at(&view, ring, sector).map(|index| (index, view.slots[index].clone()))
            });
        self.wheel_slot_selected = slot.as_ref().map(|(index, _)| *index);
        let label = slot
            .as_ref()
            .map(|(_, slot)| slot.label.clone())
            .unwrap_or_default();
        self.wheel_slot_label
            .update(cx, |input, cx| input.set_text(label, cx));
        if let Some((_, slot)) = &slot {
            if let ActionSpec::Local(action) = &slot.action {
                self.wheel_local_editor.load(action, cx);
            }
            if let ActionSpec::Selection(
                crate::selection_actions::SelectionAction::SearchOrOpenFile { url }
                | crate::selection_actions::SelectionAction::SearchPrefixOrOpenFile { url },
            ) = &slot.action
            {
                self.wheel_search_url
                    .update(cx, |input, cx| input.set_text(url.clone(), cx));
            }
        }
        self.wheel_slot_shortcut
            .update(cx, |input, cx| input.set_text("", cx));
    }

    /// 离开格子前保存名称。写入失败时由调用方保留选中项和输入框。
    fn flush_wheel_label(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((view, (ring, sector))) = self.wheel_view().zip(self.wheel_cell) else {
            return true;
        };
        let Some(slot) = slot_at(&view, ring, sector) else {
            return true;
        };
        let label = self.wheel_slot_label.read(cx).text().trim().to_string();
        if label.is_empty() || label == view.slots[slot].label {
            return true;
        }
        self.edit_wheel_view("名称已保存。", cx, |view| {
            view.slots[slot].label = label;
            Ok(())
        })
    }

    /// 点格子：移动中则把动作移到这里（有动作就互换），否则选中或取消选中。
    pub(super) fn select_wheel_cell(&mut self, cell: (u8, u8), cx: &mut Context<Self>) {
        if self.wheel_moving {
            if let Some(from) = self.wheel_cell.filter(|from| *from != cell) {
                if !self.edit_wheel_view("已移动。", cx, |view| {
                    let slot = slot_at(view, from.0, from.1).ok_or("要移动的动作已不存在。")?;
                    place_slot(view, slot, cell.0, cell.1)
                }) {
                    return;
                }
                self.wheel_cell = Some(cell);
                self.load_wheel_cell(cx);
            }
            self.wheel_moving = false;
            cx.notify();
            return;
        }
        if !self.flush_wheel_label(cx) {
            return;
        }
        self.wheel_cell = (self.wheel_cell != Some(cell)).then_some(cell);
        self.wheel_replacing = false;
        self.wheel_source_binding = None;
        self.load_wheel_cell(cx);
        cx.notify();
    }

    pub(super) fn deselect_wheel_cell(&mut self, cx: &mut Context<Self>) {
        if !self.flush_wheel_label(cx) {
            return;
        }
        self.wheel_cell = None;
        self.wheel_moving = false;
        self.wheel_replacing = false;
        self.load_wheel_cell(cx);
        cx.notify();
    }

    pub(super) fn set_wheel_moving(&mut self, moving: bool, cx: &mut Context<Self>) {
        if !self.flush_wheel_label(cx) {
            return;
        }
        self.wheel_moving = moving;
        cx.notify();
    }

    pub(super) fn set_wheel_replacing(&mut self, replacing: bool, cx: &mut Context<Self>) {
        if !self.flush_wheel_label(cx) {
            return;
        }
        self.wheel_replacing = replacing;
        self.wheel_history_change = None;
        self.wheel_source_binding = None;
        cx.notify();
    }

    pub(super) fn set_wheel_scope(&mut self, scope: Option<WheelScope>, cx: &mut Context<Self>) {
        if !self.flush_wheel_label(cx) {
            return;
        }
        self.wheel_scope = scope;
        self.wheel_scope_open = false;
        self.wheel_cell = None;
        self.wheel_moving = false;
        self.wheel_replacing = false;
        self.wheel_copy_target
            .update(cx, |input, cx| input.set_text("", cx));
        self.load_wheel_cell(cx);
        cx.notify();
    }

    pub(super) fn choose_wheel_application(&mut self, process: &str, cx: &mut Context<Self>) {
        self.process_picker.close(cx);
        let existing = self
            .selected_wheel_index()
            .and_then(|index| self.wheels.wheels[index].override_for_process(Some(process)))
            .map(|app| app.process.clone());
        if let Some(name) = existing {
            self.set_wheel_scope(Some(WheelScope::App(name)), cx);
        } else {
            self.wheel_copy_target
                .update(cx, |input, cx| input.set_text(process.to_owned(), cx));
            cx.notify();
        }
    }

    pub(super) fn copy_wheel_layout(&mut self, browser: bool, cx: &mut Context<Self>) {
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let target = match crate::wheels::application_target(
            self.wheel_copy_target.read(cx).text_ref().trim(),
        ) {
            Ok(target) => target,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        if let Some(existing) = self.wheels.wheels[index].override_for_process(Some(&target)) {
            self.set_wheel_scope(Some(WheelScope::App(existing.process.clone())), cx);
            return;
        }
        let mut proposed = self.wheels.clone();
        let source = self.wheel_scope_for(&proposed.wheels[index]);
        let source_process = source.as_ref().and_then(WheelScope::process);
        if let Err(error) =
            proposed.wheels[index].copy_layout_to_application(source_process, &target)
        {
            self.error = Some(error);
            cx.notify();
            return;
        }
        if browser {
            proposed.wheels[index]
                .app_overrides
                .last_mut()
                .expect("刚追加的布局")
                .slots = browser_slots();
        }
        let incompatible = proposed.wheels[index]
            .override_for_process(Some(&target))
            .is_some_and(|app| {
                app.slots.iter().any(|slot| {
                    chrome_links::layout_mismatch(Some(&target), &slot.action).is_some()
                })
            });
        if self.commit_wheels(proposed, cx) {
            self.set_wheel_scope(Some(WheelScope::App(target.clone())), cx);
            self.status = if incompatible {
                format!("已创建 {target} 布局。不适用的动作已保留，请更换灰色格子。")
            } else {
                format!("已创建 {target} 的应用布局。")
            };
        }
    }

    pub(super) fn confirm_wheel_layout_reset(&mut self, cx: &mut Context<Self>) {
        let Some((id, process)) = self.wheel_reset_pending.take() else {
            return;
        };
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        if self.wheels.wheels[index].id != id
            || !matches!(&self.wheel_scope, Some(WheelScope::App(current)) if current == &process)
        {
            return;
        }
        let mut proposed = self.wheels.clone();
        if let Err(error) = proposed.wheels[index].remove_application_layout(&process) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        if self.commit_wheels(proposed, cx) {
            self.set_wheel_scope(None, cx);
            self.status = format!("{process} 已改用通用布局。");
        }
    }

    fn put_wheel_action(&mut self, label: String, action: ActionSpec, cx: &mut Context<Self>) {
        let Some(cell) = self.wheel_cell else {
            return;
        };
        // 复制已有触发器里的历史动作，也不能跳过旧参数的更换确认。
        if self.review_history_change(&action, cell, cx) {
            return;
        }
        if let Some(error) = self.wheel_page_mismatch(&action) {
            self.error = Some(error.into());
            cx.notify();
            return;
        }
        let status = format!("已放入“{label}”。");
        if self.edit_wheel_view(status, cx, |view| put_action(view, cell, label, action)) {
            self.wheel_replacing = false;
        }
    }

    pub(super) fn put_wheel_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some((label, preset)) = WHEEL_PRESETS.get(index) {
            self.put_wheel_action((*label).into(), preset_action(preset), cx);
        }
    }

    pub(super) fn put_wheel_eaclip(&mut self, verb: crate::eaclip::Verb, cx: &mut Context<Self>) {
        let action = ActionSpec::Plugin(crate::plugins::PluginActionRef::eaclip(verb));
        if let Some(error) = self.wheel_editor_unavailable(&action) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        self.put_wheel_action(verb.wheel_label().into(), action, cx);
    }

    /// 自定义快捷键以按键写法作为初始名称，放入后可在面板里改名。
    pub(super) fn put_wheel_shortcut(&mut self, cx: &mut Context<Self>) {
        match ShortcutAction::parse(&self.wheel_slot_shortcut.read(cx).text()) {
            Ok(shortcut) => {
                let label = shortcut.display().chars().take(30).collect();
                self.put_wheel_action(label, ActionSpec::SendShortcut(shortcut), cx);
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    pub(super) fn put_wheel_local_action(&mut self, cx: &mut Context<Self>) {
        self.put_wheel_action(
            "本地动作".into(),
            ActionSpec::Local(crate::local_editor::initial_action()),
            cx,
        );
    }

    /// 复制已有触发器的动作；之后与原触发器互不影响。
    pub(super) fn put_wheel_binding(&mut self, binding_id: u64, cx: &mut Context<Self>) {
        let Some(binding) = self.binding(binding_id).cloned() else {
            return;
        };
        if matches!(
            binding.action,
            ActionSpec::ShowPanel | ActionSpec::ShowWheel(_)
        ) {
            return;
        }
        let label: String = binding.message.trim().chars().take(30).collect();
        let label = if label.is_empty() {
            "动作".into()
        } else {
            label
        };
        self.put_wheel_action(label, binding.action, cx);
    }

    pub(super) fn save_wheel_search(&mut self, cx: &mut Context<Self>) {
        let Some((ring, sector)) = self.wheel_cell else {
            return;
        };
        let url = self.wheel_search_url.read(cx).text();
        let label = self.wheel_slot_label.read(cx).text().trim().to_owned();
        self.edit_wheel_view("搜索网址已保存。", cx, |view| {
            let index = slot_at(view, ring, sector).ok_or("这个格子是空的。")?;
            let slot = &mut view.slots[index];
            let ActionSpec::Selection(original) = &slot.action else {
                return Err("格子动作已改变，请重新选择。".into());
            };
            let action = original
                .with_search_url(url)
                .ok_or("格子动作已改变，请重新选择。")?;
            action.validate()?;
            if !label.is_empty() {
                slot.label = label;
            }
            slot.action = ActionSpec::Selection(action);
            Ok(())
        });
    }

    pub(super) fn save_wheel_local(&mut self, cx: &mut Context<Self>) {
        let Some((ring, sector)) = self.wheel_cell else {
            return;
        };
        let action = match self.wheel_local_editor.snapshot(cx) {
            Ok(action) => action,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let label = self.wheel_slot_label.read(cx).text().trim().to_owned();
        self.edit_wheel_view("本地动作已保存。", cx, |view| {
            let slot = slot_at(view, ring, sector).ok_or("这个格子是空的。")?;
            if !label.is_empty() {
                view.slots[slot].label = label;
            }
            view.slots[slot].action = ActionSpec::Local(action);
            Ok(())
        });
    }

    pub(super) fn remove_wheel_cell(&mut self, cx: &mut Context<Self>) {
        if let Some(cell) = self.wheel_cell {
            let scope = self.wheel_scope.clone();
            if !self.edit_wheel_view("已移除。", cx, |view| remove_at(view, cell)) {
                return;
            }
            if let Some(WheelScope::AppScene { process, name }) = scope {
                let remains = self
                    .selected_wheel_index()
                    .and_then(|index| {
                        self.wheels.wheels[index].override_for_process(Some(&process))
                    })
                    .is_some_and(|app| {
                        app.slots
                            .iter()
                            .any(|slot| slot.scene.as_ref() == Some(&name))
                    });
                if !remains {
                    self.wheel_scope = Some(WheelScope::App(process));
                    self.status = "已移除最后一个场景格，返回所属应用布局。".into();
                }
                self.wheel_cell = None;
                self.wheel_hover = None;
                self.wheel_moving = false;
                self.wheel_replacing = false;
                self.load_wheel_cell(cx);
                cx.notify();
            }
        }
    }

    pub(super) fn resize_wheel_ring(&mut self, ring: u8, delta: i8, cx: &mut Context<Self>) {
        let Some((sectors, half_step)) = self
            .wheel_view()
            .and_then(|view| ring_geometry(&view, ring))
        else {
            return;
        };
        let Some(next) = sectors
            .checked_add_signed(delta)
            .filter(|next| (2..=16).contains(next))
        else {
            return;
        };
        let status = format!("{}改为 {next} 格。", RING_NAMES[usize::from(ring)]);
        self.edit_wheel_view(status, cx, |view| {
            set_ring_layout(view, ring, next, half_step)
        });
    }

    /// 切换轮盘前先保存正在编辑的名称。
    pub(super) fn switch_wheel(&mut self, id: String, cx: &mut Context<Self>) {
        if self.flush_wheel_label(cx) {
            self.select_wheel(id, cx);
        }
    }

    pub(super) fn open_wheel_slot(
        &mut self,
        key: WheelSlotKey,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        if self.wheels_error.is_some() {
            return;
        }
        let location = self
            .wheels
            .wheels
            .iter()
            .find(|wheel| wheel.id == key.wheel_id)
            .and_then(|wheel| wheel_slot_view_location(wheel, &key, label, &self.wheel_scenes));
        let Some((scope, cell)) = location else {
            return;
        };
        if !self.flush_wheel_label(cx) {
            return;
        }
        self.select_wheel(key.wheel_id, cx);
        if scope.is_some() {
            self.set_wheel_scope(scope, cx);
        }
        self.select_wheel_cell(cell, cx);
    }

    pub(super) fn select_wheel(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(wheel) = self.wheels.wheels.iter().find(|wheel| wheel.id == id) else {
            return;
        };
        let name = wheel.name.clone();
        self.wheel_preview = None;
        self.smooth_scroll.cancel("wheel-editor-content");
        self.smooth_scroll.cancel("wheel-source-list");
        self.wheel_selected = Some(id);
        self.wheel_copy_target
            .update(cx, |input, cx| input.set_text("", cx));
        self.wheel_cell = None;
        self.wheel_moving = false;
        self.wheel_replacing = false;
        self.wheel_scope = None;
        self.wheel_scope_open = false;
        self.wheel_hover = None;
        self.wheel_source_binding = None;
        self.wheel_name
            .update(cx, |input, cx| input.set_text(name, cx));
        self.load_wheel_cell(cx);
        cx.notify();
    }

    pub(super) fn create_wheel(&mut self, cx: &mut Context<Self>) {
        let number = match next_wheel_number(&self.wheels, self.triggers.bindings()) {
            Ok(number) => number,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        if !self.flush_wheel_label(cx) {
            return;
        }
        let mut definition = Wheels::default().wheels.remove(0);
        definition.id = format!("orbit-{number}");
        definition.name = format!("新轮盘 {number}");
        let id = definition.id.clone();
        let mut proposed = self.wheels.clone();
        proposed.wheels.push(definition);
        if self.commit_replacements(proposed, true, cx) {
            self.select_wheel(id, cx);
        }
    }

    pub(super) fn save_wheel_name(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let mut proposed = self.wheels.clone();
        let name = self.wheel_name.read(cx).text();
        proposed.wheels[index].name = name.trim().into();
        if self.commit_wheels(proposed, cx) && name != self.wheels.wheels[index].name {
            let saved = self.wheels.wheels[index].name.clone();
            self.wheel_name
                .update(cx, |input, cx| input.set_text(saved, cx));
        }
    }

    pub(super) fn set_wheel_accent(&mut self, accent: WheelAccent, cx: &mut Context<Self>) {
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let mut proposed = self.wheels.clone();
        proposed.wheels[index].accent = accent;
        self.commit_wheels(proposed, cx);
    }

    pub(super) fn remove_wheel(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let id = self.wheels.wheels[index].id.clone();
        if self.triggers.bindings().iter().any(|binding| matches!(&binding.action, ActionSpec::ShowWheel(reference) if reference.wheel_id == id)) {
            self.error = Some("此轮盘仍被触发器引用，请先删除或更改对应呼出绑定。".into());
            cx.notify(); return;
        }
        let mut proposed = self.wheels.clone();
        proposed.wheels.remove(index);
        if self.commit_wheels(proposed, cx) {
            self.wheel_selected = None;
            self.wheel_cell = None;
            if let Some(wheel) = self.wheels.wheels.first() {
                self.select_wheel(wheel.id.clone(), cx);
            }
        }
    }

    pub(super) fn choose_draft_wheel(&mut self, id: String, cx: &mut Context<Self>) {
        self.draft_action = ActionSpec::ShowWheel(WheelActionRef { wheel_id: id });
        cx.notify();
    }

    /// 选中应用布局时，展示和修改的必须是同一个可用于该应用的绑定。
    pub(super) fn displayed_wheel_binding(
        &self,
        wheel: &WheelDefinition,
    ) -> Option<&crate::settings::Binding> {
        match self.wheel_scope_for(wheel) {
            Some(WheelScope::App(process) | WheelScope::AppScene { process, .. }) => {
                application_binding(self.triggers.bindings(), &wheel.id, &process)
            }
            _ => wheel_binding(self.triggers.bindings(), &wheel.id),
        }
    }

    pub(super) fn bind_wheel(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        if self.recording || !self.flush_wheel_label(cx) {
            return;
        }
        let wheel = &self.wheels.wheels[index];
        let existing = self.displayed_wheel_binding(wheel);
        if self.pending.is_some()
            || self
                .selected
                .filter(|id| existing.is_none_or(|binding| *id != binding.spec.id))
                .and_then(|id| self.binding(id))
                .is_some_and(|binding| self.has_binding_edits(binding, cx))
        {
            self.error = Some("触发器中还有未保存的编辑，请先保存或取消。".into());
            cx.notify();
            return;
        }
        if let Some(existing) = existing {
            let id = existing.spec.id;
            if self.selected == Some(id) {
                self.open_page(Page::Triggers, cx);
            } else {
                self.select(id, cx);
            }
            return;
        }
        let scope = match self.wheel_scope_for(wheel) {
            Some(WheelScope::App(process) | WheelScope::AppScene { process, .. }) => {
                match application_scope(&process) {
                    Ok(scope) => scope,
                    Err(error) => {
                        self.error = Some(error);
                        cx.notify();
                        return;
                    }
                }
            }
            _ => Default::default(),
        };
        let wheel_id = wheel.id.clone();
        let message = format!("打开{}", wheel.name);
        let Some(id) = self.draft_id(None) else {
            cx.notify();
            return;
        };
        self.open_page(Page::Triggers, cx);
        self.edited_spec = None;
        self.scene_edit = None;
        self.scene_picker_open = false;
        let mut spec = crate::presets::PRESETS
            .iter()
            .find(|preset| preset.key == "right-quick-drag")
            .expect("快速拖拽预设随程序提供")
            .spec(id);
        spec.process_scope = scope;
        self.load_trigger_fields(&spec, cx);
        self.conflict = self.check_draft_trigger(&spec, None).err();
        self.pending = Some(spec);
        self.load_action(ActionSpec::ShowWheel(WheelActionRef { wheel_id }), cx);
        self.message
            .update(cx, |input, cx| input.set_text(message, cx));
        self.confirm_delete = None;
        self.status = "已选择“右键快速拖拽”触发预设，检查参数后保存生效。".into();
        cx.notify();
    }

    pub(super) fn preview_wheel(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.wheels_error.is_some() {
            return;
        }
        self.wheel_reset_pending = None;
        // 在 Reflex 里打开真实浮窗只会按 Reflex 的前台身份匹配，不能代表目标应用。
        if (self.test_data && !self.listen) || self.wheel_scope.is_some() {
            self.wheel_preview = Some(WheelPreview::default());
            cx.notify();
        } else if let Some(id) = self.wheel_selected.clone() {
            self.open_wheel(&id, cx);
        }
    }

    pub(super) fn preview_wheel_cell(&mut self, cell: (u8, u8), cx: &mut Context<Self>) {
        if self.recording {
            return;
        }
        let Some(view) = self.wheel_view() else {
            return;
        };
        let Some(preview) = &mut self.wheel_preview else {
            return;
        };
        preview.selected = Some(cell);
        if self.wheel_scope.is_some() {
            cx.notify();
            return;
        }
        if let Some(slot) = preview.selected_slot(&view) {
            match preview_action(&slot.action, self.action_service.catalog()) {
                PreviewAction::Notification => self.show_message(
                    Vec::new(),
                    format!("{} · {}", view.name, slot.label),
                    HitSource::Preview,
                    cx,
                ),
                PreviewAction::BrowseHistory => {
                    self.status = "已从轮盘打开本测试档文本历史。点“轮盘”可返回编辑。".into();
                    self.open_page(Page::TextHistory, cx);
                }
                PreviewAction::Describe => {}
            }
        }
        cx.notify();
    }

    pub(super) fn hide_wheel(&mut self, cx: &mut Context<Self>) {
        if self
            .active_wheel
            .as_ref()
            .is_some_and(ActiveWheel::is_trial)
        {
            self.clear_wheel_trial();
        }
        if let Some(drag) = self.drag_wheel_session.take() {
            self.send(BackendCommand::CancelDrag {
                session: drag.session,
            });
        }
        self.wheel_generation = self.wheel_generation.wrapping_add(1);
        if let Some(wheel) = self.wheel_window {
            let _ = wheel.update(cx, |view, window, _| view.hide(window));
        }
        self.wheel_active = None;
        self.active_wheel = None;
        self.wheel_target = None;
        if self.wheel_registered.take().is_some() {
            self.send(BackendCommand::SetPanelWindow(None));
        }
    }

    fn hide_panel_for_wheel(&mut self, cx: &mut Context<Self>) {
        self.panel_show_generation = self.panel_show_generation.wrapping_add(1);
        if let Some(panel) = self.panel {
            let _ = panel.update(cx, |view, window, _| view.hide(window));
        }
        if self.panel_registered.take().is_some() {
            self.send(BackendCommand::SetPanelWindow(None));
        }
    }

    pub(super) fn prewarm_drag_wheel(&mut self, cx: &mut Context<Self>) {
        if self.wheel_window.is_some()
            || !self.triggers.bindings().iter().any(|binding| {
                binding.enabled
                    && matches!(binding.spec.activation, Activation::Drag { .. })
                    && matches!(binding.action, ActionSpec::ShowWheel(_))
            })
        {
            return;
        }
        // 只准备隐藏窗口。前台、布局和拖拽起点仍在命中时确定，失败后可在呼出时重试。
        if let Err(error) = self.prepare_wheel(cx) {
            self.error = Some(error);
        }
    }

    fn prepare_wheel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<WindowHandle<RadialWheel>, String> {
        if let Some(wheel) = self.wheel_window {
            return Ok(wheel);
        }
        let requests = self.wheel_sender.clone();
        let wake = self.ui_wake.clone();
        let bounds = Bounds::centered(None, size(px(WHEEL_SIZE), px(WHEEL_SIZE)), cx);
        let mut preparation_error = None;
        let wheel = cx
            .open_window(wheel_window_options(bounds), |window, cx| {
                match HasWindowHandle::window_handle(&*window).map(|handle| handle.as_raw()) {
                    Ok(RawWindowHandle::Win32(handle)) => {
                        preparation_error =
                            omnitrigger_windows::prepare_wheel_window(handle.hwnd.get()).err();
                    }
                    _ => preparation_error = Some("无法取得轮盘窗口句柄。".into()),
                }
                cx.new(|cx| RadialWheel::new(requests, wake, window, cx))
            })
            .map_err(|error| format!("准备轮盘失败：{error}"))?;
        if let Some(error) = preparation_error {
            let _ = wheel.update(cx, |_, window, _| window.remove_window());
            return Err(error);
        }
        self.wheel_window = Some(wheel);
        Ok(wheel)
    }

    fn wheel_slot_states(&self, wheel: &ActiveWheel) -> Vec<Option<String>> {
        wheel
            .definition
            .slots
            .iter()
            .zip(&wheel.runtime_ids)
            .enumerate()
            .map(|(index, (slot, runtime_id))| {
                if let Some(reason) = wheel.trial_blocked(index, slot) {
                    return Some(reason.into());
                }
                if self.paused || !self.ready {
                    return Some("监听尚未就绪或已暂停。".into());
                }
                if let Some(reason) = wheel.target_error(slot) {
                    return Some(reason.into());
                }
                self.action_unavailable_reason(&slot.action)
                    .map(|reason| {
                        legacy_feedback::unavailable(slot, self.test_data)
                            .map_or(reason, str::to_owned)
                    })
                    .or_else(|| {
                        self.action_busy(*runtime_id, &slot.action)
                            .then(|| "此动作仍在执行，请稍后重试。".into())
                    })
            })
            .collect()
    }

    pub(super) fn open_wheel(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open_wheel_for(id, None, cx);
    }

    pub(super) fn open_wheel_for(
        &mut self,
        id: &str,
        original: Option<omnitrigger_windows::ShortcutTarget>,
        cx: &mut Context<Self>,
    ) {
        self.open_wheel_placed(id, None, original, false, cx);
    }

    fn present_wheel(
        &mut self,
        id: &str,
        placement: Option<DragPlacement>,
        original: Option<omnitrigger_windows::ShortcutTarget>,
        ticket: Option<std::rc::Rc<crate::reflex_home::WheelTrial>>,
        cx: &mut Context<Self>,
    ) {
        if self.recording {
            self.status = "请先结束录制，再打开轮盘。".into();
            cx.notify();
            return;
        }
        if self.paused || !self.ready {
            self.error = Some("请先恢复输入监听，再打开轮盘。".into());
            cx.notify();
            return;
        }
        if let Some(error) = &self.wheels_error {
            self.error = Some(error.clone());
            cx.notify();
            return;
        }
        let Some(definition) = self
            .wheels
            .wheels
            .iter()
            .find(|wheel| wheel.id == id)
            .cloned()
        else {
            self.error = Some(format!("轮盘“{id}”不存在，请在轮盘页重新选择。"));
            cx.notify();
            return;
        };
        let already_open = self.wheel_active.as_deref() == Some(id)
            && self.wheel_window.is_some_and(|wheel| {
                wheel
                    .update(cx, |view, _, _| view.is_visible())
                    .unwrap_or(false)
            });
        self.hide_wheel(cx);
        self.hide_panel_for_wheel(cx);
        if already_open && placement.is_none() {
            cx.notify();
            return;
        }
        let target = match original
            .map_or_else(omnitrigger_windows::capture_shortcut_target, |target| {
                omnitrigger_windows::ensure_shortcut_target(target).map(|()| target)
            }) {
            Ok(target) => target,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let process = match wheel_layout_process(
            &definition,
            placement.is_some(),
            omnitrigger_windows::shortcut_target_context(target),
        ) {
            Ok(process) => process,
            Err(hint) => {
                self.error = Some(hint.into());
                self.show_toast(Vec::new(), hint.into(), HitSource::Wheel, cx);
                return;
            }
        };
        let (scene_process, role) = omnitrigger_windows::shortcut_target_scene_context(target)
            .map_or(
                (None, omnitrigger_core::WindowRole::Unknown),
                |(process, role)| (Some(process), role),
            );
        let context = crate::wheel_scenes::TargetContext {
            process: scene_process.as_deref(),
            role,
        };
        let mut wheel = match ActiveWheel::for_target(
            &definition,
            &self.wheel_scenes,
            process.as_deref(),
            context,
            &mut self.wheel_runtime_ids,
            &mut self.triggers,
        ) {
            Ok(wheel) => wheel,
            Err(error) => {
                self.error = Some(error.message());
                cx.notify();
                return;
            }
        };
        if let Some(ticket) = ticket {
            if let Err(reason) = wheel.apply_trial(
                ticket,
                &definition,
                &self.wheel_scenes,
                process.as_deref(),
                context,
            ) {
                self.show_toast(Vec::new(), reason, HitSource::Wheel, cx);
                return;
            }
        } else {
            self.apply_local_wheel(&mut wheel, &definition, process.as_deref(), context);
        }
        let allowed = wheel.trial.as_ref().map(|t| t.enabled.clone());
        let wheel_size = crate::radial_wheel::wheel_size(&wheel.definition);
        let window = match self.prepare_wheel(cx) {
            Ok(window) => window,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let states = self.wheel_slot_states(&wheel);
        let definition = wheel.definition.clone();
        let generation = self.wheel_generation;
        let wheel_id = id.to_string();
        self.active_wheel = Some(wheel);
        let result = window.update(cx, |view, window, cx| {
            view.present(definition, generation, states, self.test_data, window, cx);
            if let Some(mask) = allowed {
                view.begin_trial(mask, cx);
            }
            if let Some(drag) = placement {
                view.begin_drag(
                    drag.origin,
                    drag.cancel_radius_px,
                    drag.position,
                    drag.scale,
                    cx,
                );
            }
            match HasWindowHandle::window_handle(&*window).map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            }
        });
        let Ok(Some(handle)) = result else {
            self.error = Some("轮盘窗口不可用。".into());
            self.hide_wheel(cx);
            cx.notify();
            return;
        };
        self.wheel_active = Some(wheel_id);
        self.wheel_target = Some(target);
        // 原生显示可能同步发送窗口消息；在当前 GPUI 状态借用结束后提交。
        cx.spawn(async move |this, cx| {
            let allowed = this
                .update(cx, |this, cx| {
                    this.wheel_generation == generation
                        && this.wheel_active.is_some()
                        && this.wheel_target == Some(target)
                        && this.ready
                        && !this.paused
                        && !this.recording
                        && window
                            .update(cx, |view, _, _| view.is_visible())
                            .unwrap_or(false)
                })
                .unwrap_or(false);
            if !allowed {
                return;
            }
            let shown = if omnitrigger_windows::capture_shortcut_target().ok() != Some(target) {
                Err("前台窗口已切换，已取消打开轮盘。".into())
            } else if let Some(drag) = placement {
                omnitrigger_windows::show_wheel_at_point_with_size(
                    handle,
                    drag.origin.0,
                    drag.origin.1,
                    wheel_size,
                    wheel_size,
                )
            } else {
                omnitrigger_windows::show_wheel_at_cursor_with_size(handle, wheel_size, wheel_size)
            };
            let should_hide = this
                .update(cx, |this, cx| {
                    if this.wheel_generation != generation {
                        return window
                            .update(cx, |view, _, _| !view.is_visible())
                            .unwrap_or(true);
                    }
                    match shown {
                        Ok(())
                            if omnitrigger_windows::capture_shortcut_target().ok()
                                == Some(target) =>
                        {
                            this.wheel_registered = Some(handle);
                            this.send(BackendCommand::SetPanelWindow(Some(handle)));
                            this.status = if this
                                .active_wheel
                                .as_ref()
                                .is_some_and(ActiveWheel::is_trial)
                            {
                                "直连试用 · 快拖松手不会执行，请点击试用格确认。"
                            } else if placement.is_some() {
                                "快速拖拽已认领：按住移动选择，松开鼠标键执行，回到起点取消。"
                            } else {
                                "轨道轮盘已打开：移动选择后点击，或用数字键执行。"
                            }
                            .into();
                        }
                        Ok(()) => {
                            this.hide_wheel(cx);
                        }
                        Err(error) => {
                            this.error = Some(error);
                            this.hide_wheel(cx);
                        }
                    }
                    cx.notify();
                    this.wheel_active.is_none()
                })
                .unwrap_or(true);
            if should_hide {
                omnitrigger_windows::hide_panel_window(handle);
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn refresh_wheel(&self, cx: &mut Context<Self>) {
        if let Some(window) = self.wheel_window {
            if !window
                .update(cx, |view, _, _| view.is_visible())
                .unwrap_or(false)
            {
                return;
            }
            if let Some(wheel) = &self.active_wheel {
                let states = self.wheel_slot_states(wheel);
                let _ = window.update(cx, |view, _, cx| view.update_states(states, cx));
            }
        }
    }

    pub(super) fn handle_drag_event(
        &mut self,
        event: DragEvent,
        foreground: isize,
        press: u64,
        cx: &mut Context<Self>,
    ) {
        match event.phase {
            DragPhase::Started => {
                let Some(binding) = self.binding(event.id).cloned() else {
                    return;
                };
                let ActionSpec::ShowWheel(reference) = &binding.action else {
                    return;
                };
                // 窗外按下可以先关闭试用盘。即使 Started 经过异步交付也不能重开日常盘。
                use crate::trial_presses::Start;
                let start = self
                    .trial_presses
                    .classify(&event, press, self.wheel_generation);
                if start != Start::Forward {
                    if start == Start::CloseTrial
                        && self
                            .active_wheel
                            .as_ref()
                            .is_some_and(ActiveWheel::is_trial)
                    {
                        self.hide_wheel(cx);
                    }
                    self.send(BackendCommand::CancelDrag {
                        session: event.session,
                    });
                    cx.notify();
                    return;
                }
                let Activation::Drag {
                    min_distance_px, ..
                } = binding.spec.activation
                else {
                    return;
                };
                if !binding.enabled
                    || self.paused
                    || self.recording
                    || !self.ready
                    || !omnitrigger_windows::is_foreground_window(foreground)
                {
                    self.send(BackendCommand::CancelDrag {
                        session: event.session,
                    });
                    return;
                }
                let scale = match omnitrigger_windows::pointer_scale_at_point(
                    event.origin.0,
                    event.origin.1,
                ) {
                    Ok(scale) => scale,
                    Err(error) => {
                        self.error = Some(error);
                        self.send(BackendCommand::CancelDrag {
                            session: event.session,
                        });
                        cx.notify();
                        return;
                    }
                };
                let placement = DragPlacement {
                    origin: event.origin,
                    position: event.position,
                    cancel_radius_px: (min_distance_px / 2).max(1),
                    scale,
                };
                let Ok(target) = omnitrigger_windows::capture_matching_shortcut_target(foreground)
                else {
                    self.send(BackendCommand::CancelDrag {
                        session: event.session,
                    });
                    return;
                };
                let previous_generation = self.wheel_generation;
                self.open_wheel_placed(
                    &reference.wheel_id,
                    Some(placement),
                    Some(target),
                    true,
                    cx,
                );
                // 早期失败也不能沿用刚才已经打开的同名轮盘。
                if self.wheel_generation == previous_generation
                    || self.wheel_active.as_deref() != Some(reference.wheel_id.as_str())
                {
                    self.send(BackendCommand::CancelDrag {
                        session: event.session,
                    });
                    return;
                }
                let Some(target) = self.wheel_target else {
                    return;
                };
                let Some(wheel) = self.active_wheel.clone() else {
                    return;
                };
                self.drag_wheel_session = Some(DragWheelSession {
                    session: event.session,
                    binding_id: event.id,
                    wheel,
                    origin: event.origin,
                    cancel_radius_px: placement.cancel_radius_px,
                    scale: placement.scale,
                    target,
                });
                let generation = self.wheel_generation;
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    let alive = this
                        .update(cx, |this, cx| {
                            if this.wheel_generation != generation
                                || this
                                    .drag_wheel_session
                                    .as_ref()
                                    .is_none_or(|drag| drag.session != event.session)
                            {
                                return false;
                            }
                            if let (Some(window), Some(position)) = (
                                this.wheel_window,
                                this.backend
                                    .as_ref()
                                    .and_then(|backend| backend.pointer_position()),
                            ) {
                                let _ =
                                    window.update(cx, |view, _, cx| view.update_drag(position, cx));
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !alive {
                        break;
                    }
                })
                .detach();
            }
            DragPhase::Ended | DragPhase::Cancelled => {
                if !self.drag_wheel_session.as_ref().is_some_and(|drag| {
                    drag.session == event.session && drag.binding_id == event.id
                }) {
                    return;
                }
                let drag = self.drag_wheel_session.take().expect("会话已核验");
                let target_unchanged = omnitrigger_windows::capture_shortcut_target().ok()
                    == Some(drag.target)
                    && omnitrigger_windows::is_foreground_window(foreground);
                let still_visible = self.wheel_window.is_some_and(|window| {
                    window
                        .update(cx, |view, _, _| view.is_visible())
                        .unwrap_or(false)
                });
                if event.phase == DragPhase::Cancelled
                    || !still_visible
                    || self.paused
                    || self.recording
                    || !self.ready
                    || !target_unchanged
                {
                    self.hide_wheel(cx);
                    self.status = "拖拽轮盘已取消。".into();
                    cx.notify();
                    return;
                }
                if drag.wheel.is_trial() {
                    self.release_trial_drag(&drag, event.position, cx);
                    return;
                }
                // 普通轮盘快速甩动先于首帧显示时，仍按松手时的最终位置执行。
                self.hide_wheel(cx);
                let selected = crate::radial_wheel::drag_slot_for_definition(
                    drag.origin,
                    event.position,
                    &drag.wheel.definition,
                    drag.cancel_radius_px,
                    drag.scale,
                );
                if let Some(index) = selected {
                    match drag.wheel.selection(index) {
                        Ok((id, name, entry)) => self.execute_wheel_entry(
                            id,
                            name,
                            entry,
                            drag.wheel.local_source(id),
                            drag.target,
                            cx,
                        ),
                        Err(reason) => {
                            self.error = Some(reason.into());
                            if drag.wheel.local.is_some() {
                                self.show_toast(Vec::new(), reason.into(), HitSource::Wheel, cx);
                            }
                        }
                    }
                } else {
                    self.status = "已回到起点，取消轮盘。".into();
                }
                cx.notify();
            }
        }
    }

    fn execute_wheel_entry(
        &mut self,
        id: u64,
        wheel_name: String,
        entry: WheelSlot,
        local_source: Option<&(WheelSlotKey, WheelSlot)>,
        target: omnitrigger_windows::ShortcutTarget,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.wheel_action_issue(id, &entry, local_source) {
            self.error = Some(reason.into());
            self.show_toast(Vec::new(), reason.into(), HitSource::Wheel, cx);
            return;
        }
        let cell = self.history_cell(id, &wheel_name, &entry);
        let label = format!("{wheel_name} · {}", entry.label);
        if let Some(reason) = self.action_unavailable_reason(&entry.action) {
            self.record_unsubmitted_cell(&entry, label, cell);
            if let Some(hint) = legacy_feedback::unavailable(&entry, self.test_data) {
                self.error = Some(hint.into());
                self.show_toast(Vec::new(), hint.into(), HitSource::Wheel, cx);
                return;
            }
            if let Some(notice) =
                crate::direct_feedback::Issue::Unavailable.notice(&entry.action, HitSource::Wheel)
            {
                self.direct_notice(notice, cx);
            }
            self.error = Some(reason);
            return;
        }
        if self.action_busy(id, &entry.action) {
            self.record_unsubmitted_cell(&entry, label, cell);
            if let Some(notice) =
                crate::direct_feedback::Issue::Busy.notice(&entry.action, HitSource::Wheel)
            {
                self.direct_notice(notice, cx);
            }
            self.error = Some("此轮盘动作仍在执行，请稍后重试。".into());
            return;
        }
        if matches!(entry.action, ActionSpec::EditWheel {}) {
            self.edit_invoking_layout(id, &wheel_name, &entry, local_source, cx);
            return;
        }
        if matches!(entry.action, ActionSpec::Notification) {
            self.show_message(Vec::new(), label, HitSource::Wheel, cx);
        } else {
            let route = self.dispatch_action_context(
                id,
                entry.action,
                Some(target),
                None,
                HitSource::Wheel,
                cx,
            );
            self.record_action_hit(Vec::new(), label, HitSource::Wheel, route, cell);
        }
    }

    pub(super) fn poll_wheel(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        if self
            .home
            .wheel_trial
            .as_ref()
            .is_some_and(|ticket| !self.trial_is_current(ticket))
            || self
                .active_wheel
                .as_ref()
                .and_then(|w| w.trial.as_ref())
                .is_some_and(|t| !self.trial_is_current(&t.ticket))
        {
            self.stop_wheel_trial(cx);
            changed = true;
        }
        for _ in 0..8 {
            let Ok(request) = self.wheel_requests.try_recv() else {
                break;
            };
            changed = true;
            match request {
                WheelRequest::Run {
                    wheel_id,
                    slot,
                    generation,
                    reopen_list,
                } => {
                    if generation != self.wheel_generation
                        || self.wheel_active.as_deref() != Some(&wheel_id)
                    {
                        continue;
                    }
                    let target = self.wheel_target;
                    let target_unchanged = target.is_some()
                        && omnitrigger_windows::capture_shortcut_target().ok() == target;
                    let selected = self.active_wheel.as_ref().map(|wheel| {
                        wheel.click_selection(self, target, slot, reopen_list).map(
                            |(id, name, entry)| (id, name, entry, wheel.local_source(id).cloned()),
                        )
                    });
                    let trial = self
                        .active_wheel
                        .as_ref()
                        .is_some_and(ActiveWheel::is_trial);
                    self.hide_wheel(cx);
                    if self.paused || self.recording || !self.ready || !target_unchanged {
                        self.status = "轮盘已取消：前台、监听或录制状态已变化。".into();
                        continue;
                    }
                    if let (Some(selected), Some(target)) = (selected, target) {
                        match selected {
                            Ok((id, name, entry, original)) => self.execute_wheel_entry(
                                id,
                                name,
                                entry,
                                original.as_ref(),
                                target,
                                cx,
                            ),
                            Err(reason) if trial => {
                                self.show_toast(Vec::new(), reason.into(), HitSource::Wheel, cx)
                            }
                            Err(reason) => self.error = Some(reason.into()),
                        }
                    }
                }
                WheelRequest::Configure {
                    wheel_id,
                    generation,
                } => {
                    self.configure_visible_wheel(&wheel_id, generation, cx);
                }
                WheelRequest::Close => {}
            }
        }
        let visible = self.wheel_window.is_some_and(|wheel| {
            wheel
                .update(cx, |view, _, _| view.is_visible())
                .unwrap_or(false)
        });
        let cancelled = visible
            && (self.recording
                || self.paused
                || !self.ready
                || self.wheel_target.is_some_and(|target| {
                    omnitrigger_windows::capture_shortcut_target().ok() != Some(target)
                }));
        if (self.wheel_active.is_some() && !visible) || cancelled {
            self.hide_wheel(cx);
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_wheel_waits_for_native_no_activate_show() {
        let options = wheel_window_options(Bounds::default());
        assert!(!options.show, "创建时显示会在不激活样式生效前打断拖拽");
        assert!(!options.focus);
    }

    #[test]
    fn fast_drag_does_not_select_a_shared_slot_when_the_application_is_unknown() {
        use crate::{eaclip::Verb, plugins::PluginActionRef, wheel_scenes::TargetContext};
        let mut wheel = wheel(&[at(0, 0, 8)]);
        wheel.app_overrides.clear();
        let shared = wheel.slots[0].action.clone();
        let direct = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        let mut select = |definition: &WheelDefinition, drag, context| {
            let process = wheel_layout_process(definition, drag, context)?;
            // 即使场景没有识别结果，已确定的应用布局也依旧可用。
            let active = ActiveWheel::for_target(
                definition,
                &none(),
                process.as_deref(),
                TargetContext {
                    process: None,
                    role: omnitrigger_core::WindowRole::Unknown,
                },
                &mut HashMap::new(),
                &mut triggers,
            )
            .unwrap();
            active.selection(0).map(|(_, _, slot)| slot.action)
        };
        let unknown = || Err("PRIVATE".to_owned());
        assert_eq!(select(&wheel, true, unknown()).unwrap(), shared);
        wheel
            .copy_layout_to_application(None, "Chrome.EXE")
            .unwrap();
        wheel.app_overrides[0].slots[0].action = direct.clone();
        let hint = select(&wheel, true, unknown()).unwrap_err();
        assert!(hint.contains("已取消快拖") && !hint.contains("PRIVATE"));
        assert_eq!(select(&wheel, false, unknown()).unwrap(), shared);
        assert_eq!(select(&wheel, true, Ok("Code.exe".into())).unwrap(), shared);
        assert_eq!(
            select(&wheel, true, Ok("chrome.exe".into())).unwrap(),
            direct
        );
    }

    #[test]
    fn finds_the_editor_cell_for_legacy_application_and_scene_slots() {
        let mut source = wheel(&[None, None]);
        let scenes = CompiledScenes::default();
        let key = WheelSlotKey::new(&source, None, 1);
        assert_eq!(
            wheel_slot_view_location(&source, &key, &source.slots[1].label, &scenes),
            Some((None, (0, 1)))
        );
        assert!(wheel_slot_view_location(&source, &key, "已改名", &scenes).is_none());

        let application = wheel(&[at(2, 3, 8)]);
        let label = application.slots[0].label.clone();
        source
            .app_overrides
            .push(crate::wheels::WheelApplicationOverride {
                process: "Chrome.exe".into(),
                slots: application.slots,
            });
        let key = WheelSlotKey::new(&source, Some("chrome.exe"), 0);
        assert_eq!(
            wheel_slot_view_location(&source, &key, &label, &scenes),
            Some((Some(WheelScope::App("Chrome.exe".into())), (2, 3)))
        );

        convert_to_positions(&mut source);
        let mut override_slot = source.slots[0].clone();
        override_slot.label = "写作剪贴板".into();
        override_slot.scene = Some("writing".into());
        let key = WheelSlotKey::new(&source, None, source.slots.len());
        source.slots.push(override_slot);
        assert_eq!(
            wheel_slot_view_location(&source, &key, "写作剪贴板", &scenes),
            Some((Some(WheelScope::Scene("writing".into())), (0, 0)))
        );
    }

    #[test]
    fn displayed_wheel_binding_is_the_first_enabled_match_or_first_disabled_match() {
        let mut bindings = crate::settings::defaults();
        let action = ActionSpec::ShowWheel(WheelActionRef {
            wheel_id: "edit".into(),
        });
        bindings[0].action = action.clone();
        bindings[0].enabled = false;
        bindings[1].action = action.clone();
        bindings[1].enabled = true;
        bindings[1].spec.activation = Activation::Hold {
            button: omnitrigger_core::Button::Key(119),
            duration_ms: 640,
        };
        bindings[2].action = action;
        bindings[2].enabled = true;
        assert_eq!(wheel_binding(&bindings, "edit"), Some(&bindings[1]));
        bindings[1].enabled = false;
        bindings[2].enabled = false;
        assert_eq!(wheel_binding(&bindings, "edit"), Some(&bindings[0]));
        assert!(wheel_binding(&bindings, "another").is_none());
    }

    fn at(ring: u8, sector: u8, sectors: u8) -> Option<WheelPosition> {
        Some(WheelPosition {
            ring,
            sector,
            sectors,
            half_step: false,
        })
    }

    fn wheel(positions: &[Option<WheelPosition>]) -> WheelDefinition {
        let mut wheel = Wheels::default().wheels.remove(0);
        let template = wheel.slots[0].clone();
        wheel.slots = positions
            .iter()
            .enumerate()
            .map(|(index, position)| WheelSlot {
                label: format!("槽位{index}"),
                position: *position,
                ..template.clone()
            })
            .collect();
        wheel
    }

    #[test]
    fn new_and_filtered_wheels_reserve_missing_enabled_and_disabled_references() {
        let mut wheels = Wheels::default();
        wheels.wheels[0].id = "orbit-1".into();
        let mut bindings = crate::settings::defaults();
        bindings.truncate(2);
        for (index, binding) in bindings.iter_mut().enumerate() {
            binding.enabled = index == 0;
            binding.action = ActionSpec::ShowWheel(WheelActionRef {
                wheel_id: format!("orbit-{}", index + 2),
            });
        }
        assert_eq!(next_wheel_number(&wheels, &bindings).unwrap(), 4);
        let source = &wheels.wheels[0];
        let (id, name) = filtered_identity(&wheels, &bindings, &source.name).unwrap();
        assert_eq!(id, "orbit-4");
        assert!(wheel_binding(&bindings, &id).is_none());

        let old_key = WheelSlotKey::new(source, None, 0);
        let mut runtime = HashMap::from([(old_key.clone(), 123)]);
        let mut proposed = wheels.clone();
        proposed.wheels.push(WheelDefinition {
            id,
            name,
            ..source.clone()
        });
        remap_wheel_runtime_ids(&wheels, &proposed, &mut runtime);
        assert_eq!(runtime, HashMap::from([(old_key, 123)]));
    }

    #[test]
    fn filtered_identity_keeps_complete_graphemes_and_reserves_room_for_numbering() {
        let mut wheels = Wheels::default();
        let name = format!("{}👩\u{200d}💻后缀", "格".repeat(24));
        wheels.wheels[0].name = name.clone();
        for expected in [
            format!("{} · 精简", "格".repeat(24)),
            format!("{} · 精简 2", "格".repeat(23)),
        ] {
            let (id, copy_name) = filtered_identity(&wheels, &[], &name).unwrap();
            assert_eq!(copy_name, expected);
            let mut copy = wheels.wheels[0].clone();
            copy.id = id;
            copy.name = copy_name;
            wheels.wheels.push(copy);
        }
        assert_eq!(wheels.wheels[0].name, name);
        wheels.validate().unwrap();
    }

    #[test]
    fn new_and_filtered_wheels_obey_the_same_capacity_limit() {
        let mut wheels = Wheels::default();
        for _ in 1..16 {
            let (id, name) = filtered_identity(&wheels, &[], "编辑轨道").unwrap();
            let mut copy = wheels.wheels[0].clone();
            copy.id = id;
            copy.name = name;
            wheels.wheels.push(copy);
        }
        wheels.validate().unwrap();
        assert!(next_wheel_number(&wheels, &[]).is_err());
        assert!(filtered_identity(&wheels, &[], "编辑轨道").is_err());
    }

    #[test]
    fn positioning_before_omission_preserves_directions_and_existing_offsets() {
        let mut slots = wheel(&[None; 4]).slots;
        position_slots(&mut slots);
        slots.remove(1);
        assert_eq!(
            slots.iter().map(|slot| slot.position).collect::<Vec<_>>(),
            [at(0, 0, 4), at(0, 2, 4), at(0, 3, 4)]
        );
        let mut explicit = wheel(&[at(2, 7, 12)]).slots;
        explicit[0].position.as_mut().unwrap().half_step = true;
        let original = explicit.clone();
        position_slots(&mut explicit);
        assert_eq!(explicit, original);
    }

    #[test]
    fn saving_a_wheel_edit_keeps_only_the_matching_running_action() {
        use crate::{
            execution::{CommandAction, CommandExecutor},
            wheel_scenes::TargetContext,
        };
        let command = CommandAction {
            program: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args: vec!["--list".into(), "--exact".into(), "no_fixture_tests".into()],
            working_directory: None,
        };
        let mut definition = wheel(&[at(0, 0, 8), at(0, 1, 8), at(0, 2, 8)]);
        definition.slots[1].action = ActionSpec::Command(command.clone());
        let before = Wheels {
            wheels: vec![definition],
        };
        let disk = crate::wheels::tests::Scratch::new();
        disk.save(&before).unwrap();
        let mut edited_config = Wheels::load(&disk.bindings()).unwrap();
        let scenes = CompiledScenes::default();
        let edited = &mut edited_config.wheels[0];
        let mut view = scope_view(edited, None, &scenes);
        remove_at(&mut view, (0, 0)).unwrap();
        place_slot(&mut view, 0, 1, 4).unwrap();
        view.slots[0].label = "改名后的命令".into();
        store_view(edited, None, view, &scenes).unwrap();
        let executor = CommandExecutor::new();
        let mut ids = HashMap::new();
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        let mut open = |wheels: &Wheels, ids: &mut HashMap<_, _>| {
            ActiveWheel::for_target(
                &wheels.wheels[0],
                &scenes,
                None,
                TargetContext {
                    process: None,
                    role: omnitrigger_core::WindowRole::Unknown,
                },
                ids,
                &mut triggers,
            )
            .unwrap()
        };
        let initial = open(&before, &mut ids);
        let running = initial.runtime_ids[1];
        executor.submit(running, command.clone()).unwrap();
        disk.save(&edited_config).unwrap();
        let after = Wheels::load(&disk.bindings()).unwrap();
        remap_wheel_runtime_ids(&before, &after, &mut ids);
        let saved = open(&after, &mut ids);
        assert_eq!(saved.runtime_ids, initial.runtime_ids[1..]);
        assert!(executor
            .submit(saved.runtime_ids[0], command.clone())
            .is_err());

        let mut replaced = after.clone();
        let mut next_command = command.clone();
        next_command.args.push("different-fixture".into());
        put_action(
            &mut replaced.wheels[0],
            (1, 4),
            "新命令".into(),
            ActionSpec::Command(next_command.clone()),
        )
        .unwrap();
        disk.save(&replaced).unwrap();
        let replaced = Wheels::load(&disk.bindings()).unwrap();
        remap_wheel_runtime_ids(&after, &replaced, &mut ids);
        let fresh = open(&replaced, &mut ids);
        assert_eq!(fresh.runtime_ids[1], saved.runtime_ids[1]);
        assert!(executor.is_running(running));
        assert!(!executor.is_running(fresh.runtime_ids[0]));
        executor.submit(fresh.runtime_ids[0], next_command).unwrap();
    }

    #[test]
    fn remapping_duplicate_actions_prefers_same_cells_and_unique_names_within_layout() {
        let mut wheel = wheel(&[at(0, 0, 8), at(0, 1, 8), at(0, 2, 8)]);
        for slot in &mut wheel.slots {
            slot.action = ActionSpec::Notification;
        }
        wheel.slots[0].label = "重复".into();
        wheel.slots[2].label = "重复".into();
        let scene_slot = WheelSlot {
            scene: Some("edit".into()),
            ..wheel.slots[0].clone()
        };
        wheel.slots.push(scene_slot);
        wheel
            .app_overrides
            .push(crate::wheels::WheelApplicationOverride {
                process: "Editor.EXE".into(),
                slots: wheel.slots.clone(),
            });
        let before = Wheels {
            wheels: vec![wheel],
        };
        let mut after = before.clone();
        place_slot(&mut after.wheels[0], 0, 0, 1).unwrap();
        let app = &mut after.wheels[0].app_overrides[0];
        app.process = "editor.exe".into();
        for (i, slot) in app.slots.iter_mut().enumerate() {
            slot.position = at(1, i as u8, 8);
        }
        app.slots.swap(0, 1);
        let key = |app, index| WheelSlotKey::new(&before.wheels[0], app, index);
        let mut ids = HashMap::from([
            (key(None, 0), 10),
            (key(Some("editor.exe"), 0), 20),
            (key(Some("editor.exe"), 1), 21),
            (key(Some("editor.exe"), 2), 22),
            (key(Some("editor.exe"), 3), 23),
        ]);
        remap_wheel_runtime_ids(&before, &after, &mut ids);
        assert_eq!(
            ids,
            HashMap::from([
                (key(None, 0), 10),
                (key(Some("editor.exe"), 0), 21),
                (key(Some("editor.exe"), 3), 23),
            ])
        );
    }

    #[test]
    fn typed_link_keeps_its_own_slot_on_the_desktop_and_in_the_general_layout() {
        use crate::{eaclip::Verb, plugins::PluginActionRef, wheel_scenes::TargetContext};
        use omnitrigger_core::WindowRole;

        let verb = Verb::SaveTypedLink;
        let action = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
        let mut definition = wheel(&[at(0, 0, 8)]);
        definition
            .copy_layout_to_application(None, "@desktop")
            .unwrap();
        let mut ids = HashMap::new();
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        for (app, process, role, sector) in [
            (None, "omnitrigger.exe", WindowRole::Application, 1),
            (Some("@desktop"), "explorer.exe", WindowRole::Desktop, 2),
        ] {
            let scope = app.map(|name: &str| WheelScope::App(name.into()));
            let mut view = scope_view(&definition, scope.as_ref(), &none());
            put_action(
                &mut view,
                (0, sector),
                verb.wheel_label().into(),
                action.clone(),
            )
            .unwrap();
            store_view(&mut definition, scope.as_ref(), view, &none()).unwrap();
            let active = ActiveWheel::for_target(
                &definition,
                &none(),
                app,
                TargetContext {
                    process: Some(process),
                    role,
                },
                &mut ids,
                &mut triggers,
            )
            .unwrap();
            let (_, _, slot) = active.selection(1).unwrap();
            assert_eq!(slot.action, action);
            assert_eq!(slot.label, "手动收藏网址");
            assert_eq!(slot.position, at(0, sector, 8));
        }
        definition.validate().unwrap();
    }

    #[test]
    fn file_favorites_check_explorer_and_window_role_before_display_or_quick_drag() {
        use crate::{eaclip::Verb, plugins::PluginActionRef, wheel_scenes::TargetContext};
        use omnitrigger_core::WindowRole::{Application, Desktop, Taskbar, Unknown};
        let mut definition = wheel(&[at(0, 0, 8), at(0, 1, 8)]);
        definition.slots[0].action =
            ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SaveSelectedFiles));
        definition.slots[1].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::FileMenu));
        let scenes = CompiledScenes::default();
        let mut ids = HashMap::new();
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        let explorer = Some("Explorer.EXE");
        for (app, process, role, allowed) in [
            (explorer, explorer, Application, true),
            (Some("@desktop"), explorer, Desktop, true),
            (None, explorer, Application, true),
            (explorer, explorer, Taskbar, false),
            (Some("@desktop"), Some("other.exe"), Desktop, false),
            (Some("chrome.exe"), explorer, Application, false),
            (None, Some("chrome.exe"), Application, false),
            (None, None, Unknown, false),
        ] {
            let active = ActiveWheel::for_target(
                &definition,
                &scenes,
                app,
                TargetContext { process, role },
                &mut ids,
                &mut triggers,
            )
            .unwrap();
            assert_eq!(
                active.target_error(&active.definition.slots[0]).is_none(),
                allowed
            );
            assert_eq!(active.selection(0).is_ok(), allowed);
            assert!(active.selection(1).is_ok());
        }
    }

    #[test]
    fn page_actions_respect_the_foreground_snapshot_even_before_the_wheel_is_drawn() {
        use crate::{eaclip::Verb, plugins::PluginActionRef, wheel_scenes::TargetContext};
        use omnitrigger_core::WindowRole;
        let mut definition = wheel(&[at(0, 0, 8), at(0, 1, 8), at(0, 2, 8), at(0, 3, 8)]);
        definition.slots[0].action = chrome_links::LINKS[0].action();
        definition.slots[1].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
        definition.slots[2].action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::Bookmarks));
        definition.slots[3].action =
            ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SavePageLink));
        let scenes = CompiledScenes::default();
        let mut ids = HashMap::new();
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        for (app, process, role, blocked) in [
            (
                Some("chrome.exe"),
                Some("Chrome.exe"),
                WindowRole::Application,
                false,
            ),
            (
                Some("code.exe"),
                Some("code.exe"),
                WindowRole::Application,
                true,
            ),
            (None, Some("msedge.exe"), WindowRole::Application, true),
            (Some("@desktop"), None, WindowRole::Unknown, true),
            (None, None, WindowRole::Taskbar, true),
            (None, None, WindowRole::Unknown, false),
        ] {
            let active = ActiveWheel::for_target(
                &definition,
                &scenes,
                app,
                TargetContext { process, role },
                &mut ids,
                &mut triggers,
            )
            .unwrap();
            for i in 0..definition.slots.len() {
                let expected = blocked && i != 2;
                assert_eq!(
                    active.target_error(&active.definition.slots[i]).is_some(),
                    expected
                );
                assert_eq!(active.selection(i).is_err(), expected);
            }
            assert_eq!(active.definition.slots, definition.slots);
        }
    }

    #[test]
    fn running_slots_follow_their_source_across_application_and_scene_changes() {
        use crate::{
            execution::{CommandAction, CommandExecutor},
            wheel_scenes::TargetContext,
        };
        use omnitrigger_core::WindowRole;
        let command = CommandAction {
            program: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args: vec!["--list".into(), "--exact".into(), "no_fixture_tests".into()],
            working_directory: None,
        };
        let mut definition = wheel(&[at(0, 0, 8), at(0, 1, 8), at(0, 0, 8)]);
        for slot in &mut definition.slots {
            slot.action = ActionSpec::Command(command.clone());
        }
        definition.slots[2].scene = Some("edit".into());
        definition.app_overrides = vec![crate::wheels::WheelApplicationOverride {
            process: "Browser.EXE".into(),
            slots: vec![WheelSlot {
                label: "网页动作".into(),
                ..definition.slots[0].clone()
            }],
        }];
        let scenes = crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "edit":{"process_scope":{"allow":["editor"]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap();
        let mut ids = std::collections::HashMap::new();
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        let mut open = |process| {
            ActiveWheel::for_target(
                &definition,
                &scenes,
                Some(process),
                TargetContext {
                    process: Some(process),
                    role: WindowRole::Application,
                },
                &mut ids,
                &mut triggers,
            )
            .unwrap()
        };
        let global = open("other.exe");
        let browser = open("browser.exe");
        let editor = open("editor.exe");
        let executor = CommandExecutor::new();
        let (run_id, _, running) = global.selection(1).unwrap();
        executor.submit(run_id, command.clone()).unwrap();
        let (editor_id, _, moved) = editor.selection(0).unwrap();
        assert_eq!((editor_id, moved), (run_id, running));
        assert!(executor.is_running(editor_id));
        assert!(executor.submit(editor_id, command.clone()).is_err());
        for (snapshot, index) in [(&global, 0), (&editor, 1), (&browser, 0)] {
            let id = snapshot.selection(index).unwrap().0;
            assert!(!executor.is_running(id));
            executor.submit(id, command.clone()).unwrap();
        }
        assert_eq!(browser.runtime_ids, open("BROWSER.exe").runtime_ids);
        assert_eq!(global.runtime_ids, open("third.exe").runtime_ids);
        assert!(browser.selection(1).is_err());
        for (scope, snapshot, index) in [
            (None, &global, 0),
            (Some(WheelScope::Scene("edit".into())), &editor, 0),
            (Some(WheelScope::Scene("edit".into())), &editor, 1),
            (Some(WheelScope::App("Browser.EXE".into())), &browser, 0),
        ] {
            let view = scope_view(&definition, scope.as_ref(), &scenes);
            let key = editor_slot_key(&definition, scope.as_ref(), &view.slots[index]).unwrap();
            assert_eq!(ids.get(&key), snapshot.runtime_ids.get(index));
        }
    }

    #[test]
    fn reload_keeps_editable_empty_cells_and_clears_directions_removed_by_resize() {
        let view = wheel(&[at(1, 0, 4)]);
        assert_eq!(retained_cell(&view, Some((1, 0))), Some((1, 0)));
        assert_eq!(retained_cell(&view, Some((1, 3))), Some((1, 3)));
        assert_eq!(retained_cell(&view, Some((2, 7))), Some((2, 7)));
        assert_eq!(retained_cell(&view, Some((1, 4))), None);
        assert_eq!(retained_cell(&view, Some((3, 0))), None);
        assert_eq!(retained_cell(&view, None), None);
    }

    #[test]
    fn editor_preview_reads_selected_scope_and_keeps_empty_cells_empty() {
        let mut definition = wheel(&[at(0, 0, 8)]);
        let mut application = definition.slots[0].clone();
        application.label = "专用动作".into();
        application.position = at(1, 3, 8);
        let process = "test.exe".to_owned();
        definition
            .app_overrides
            .push(crate::wheels::WheelApplicationOverride {
                process: process.clone(),
                slots: vec![application],
            });
        let original = definition.clone();
        let view = scope_view(
            &definition,
            Some(&WheelScope::App(process)),
            &CompiledScenes::default(),
        );
        let mut preview = WheelPreview::default();
        assert!(preview.selected_slot(&view).is_none());
        preview.selected = Some((0, 0));
        assert!(preview.selected_slot(&view).is_none());
        preview.selected = Some((1, 3));
        assert_eq!(preview.selected_slot(&view).unwrap().label, "专用动作");
        assert_eq!(definition, original);
    }

    #[test]
    fn editor_preview_demonstrates_only_notifications_and_own_history() {
        let catalog = omnitrigger_actions::PackageCatalog::default();
        assert_eq!(
            preview_action(&ActionSpec::Notification, &catalog),
            PreviewAction::Notification
        );
        let mut call = omnitrigger_actions::ActionCall {
            package_id: "examples.n10-rust".into(),
            action_id: "toggle".into(),
            action_version: 1,
            input: serde_json::json!({}),
        };
        assert_eq!(
            preview_action(&ActionSpec::Invoke(call.clone()), &catalog),
            PreviewAction::BrowseHistory
        );
        call.input = serde_json::json!({"profile":"script-test"});
        assert_eq!(
            preview_action(&ActionSpec::Invoke(call.clone()), &catalog),
            PreviewAction::Describe
        );
        call.input = serde_json::json!({"profile":"other"});
        let external = crate::external_action::ExternalAction {
            provider: "测试".into(),
            command: crate::execution::CommandAction {
                program: "example.exe".into(),
                args: vec![],
                working_directory: None,
            },
            disabled_reason: None,
        };
        for action in [
            ActionSpec::Invoke(call),
            ActionSpec::Command(external.command.clone()),
            ActionSpec::External(external),
            preset_action(&Preset::Keys("Ctrl+W")),
            preset_action(&Preset::Window(WindowOperation::Close)),
        ] {
            assert_eq!(preview_action(&action, &catalog), PreviewAction::Describe);
        }
    }

    #[test]
    fn placing_on_occupied_direction_swaps() {
        let mut wheel = wheel(&[at(0, 0, 8), at(0, 3, 8)]);
        place_slot(&mut wheel, 0, 0, 3).unwrap();
        assert_eq!(wheel.slots[0].position, at(0, 3, 8));
        assert_eq!(wheel.slots[1].position, at(0, 0, 8));
        wheel.validate().unwrap();
    }

    #[test]
    fn swapping_across_rings_keeps_each_ring_geometry() {
        let mut wheel = wheel(&[at(0, 1, 8), at(1, 5, 16)]);
        place_slot(&mut wheel, 0, 1, 5).unwrap();
        assert_eq!(wheel.slots[0].position, at(1, 5, 16));
        assert_eq!(wheel.slots[1].position, at(0, 1, 8));
        wheel.validate().unwrap();
    }

    #[test]
    fn putting_on_empty_cell_uses_ring_geometry() {
        let mut view = wheel(&[at(0, 0, 6), at(1, 2, 12)]);
        let action = view.slots[0].action.clone();
        put_action(&mut view, (1, 7), "新".into(), action.clone()).unwrap();
        assert_eq!(view.slots[2].position, at(1, 7, 12));
        put_action(&mut view, (2, 3), "外".into(), action.clone()).unwrap();
        assert_eq!(view.slots[3].position, at(2, 3, 8));
        assert!(put_action(&mut view, (0, 6), "越界".into(), action.clone()).is_err());
        put_action(&mut view, (0, 0), "替换".into(), action).unwrap();
        assert_eq!(
            (view.slots.len(), view.slots[0].label.as_str()),
            (4, "替换")
        );
        view.validate().unwrap();
    }

    #[test]
    fn removing_keeps_other_positions_and_last_slot() {
        let mut view = wheel(&[at(0, 0, 8), at(0, 4, 8)]);
        remove_at(&mut view, (0, 0)).unwrap();
        assert_eq!(view.slots[0].position, at(0, 4, 8));
        assert!(remove_at(&mut view, (0, 4)).is_err());
        assert!(remove_at(&mut view, (0, 1)).is_err());
    }

    #[test]
    fn scope_view_edits_app_layout_and_converts_even_layout() {
        let mut definition = wheel(&[None, None]);
        definition
            .app_overrides
            .push(crate::wheels::WheelApplicationOverride {
                process: "code.exe".into(),
                slots: wheel(&[at(1, 3, 4)]).slots,
            });
        let code = WheelScope::App("code.exe".into());
        let mut view = scope_view(&definition, Some(&code), &none());
        assert!(view.app_overrides.is_empty());
        let action = view.slots[0].action.clone();
        put_action(&mut view, (1, 0), "应用".into(), action).unwrap();
        store_view(&mut definition, Some(&code), view, &none()).unwrap();
        assert_eq!(definition.app_overrides[0].slots.len(), 2);
        assert_eq!(definition.slots[0].position, None);
        let general = scope_view(&definition, None, &none());
        assert_eq!(general.slots[1].position, at(0, 1, 2));
        store_view(&mut definition, None, general, &none()).unwrap();
        definition.validate().unwrap();
    }

    fn none() -> CompiledScenes {
        CompiledScenes::default()
    }

    fn labels(view: &WheelDefinition) -> Vec<(&str, Option<&str>)> {
        view.slots
            .iter()
            .map(|slot| (slot.label.as_str(), slot.scene.as_deref()))
            .collect()
    }

    #[test]
    fn scene_view_copies_shared_slots_on_write_and_keeps_shared_layout_intact() {
        let mut definition = wheel(&[at(0, 0, 8), at(0, 1, 8)]);
        let chrome = WheelScope::Scene("chrome".into());
        // 未改动时写回不产生专属槽位。
        let view = scope_view(&definition, Some(&chrome), &none());
        store_view(&mut definition, Some(&chrome), view, &none()).unwrap();
        assert_eq!(definition.slots.len(), 2);
        // 替换通用格子与在空格新增都成为场景专属槽位，通用槽位不变。
        let mut view = scope_view(&definition, Some(&chrome), &none());
        let action = view.slots[0].action.clone();
        put_action(&mut view, (0, 1), "关闭网页".into(), action.clone()).unwrap();
        put_action(&mut view, (0, 4), "新标签".into(), action).unwrap();
        store_view(&mut definition, Some(&chrome), view, &none()).unwrap();
        definition.validate().unwrap();
        assert_eq!(
            labels(&definition),
            [
                ("槽位0", None),
                ("槽位1", None),
                ("关闭网页", Some("chrome")),
                ("新标签", Some("chrome"))
            ]
        );
        assert_eq!(
            labels(&scope_view(&definition, Some(&chrome), &none())),
            [
                ("槽位0", None),
                ("关闭网页", Some("chrome")),
                ("新标签", Some("chrome"))
            ]
        );
        assert_eq!(
            labels(&scope_view(&definition, None, &none())),
            [("槽位0", None), ("槽位1", None)]
        );
        // 场景中不能删除、移走通用动作或调整格数；删除专属槽位即恢复通用动作。
        for edit in [
            (|view: &mut WheelDefinition| remove_at(view, (0, 0))) as fn(&mut _) -> _,
            |view| place_slot(view, 0, 0, 6),
            |view| set_ring_layout(view, 0, 12, false),
        ] {
            let mut view = scope_view(&definition, Some(&chrome), &none());
            edit(&mut view).unwrap();
            let before = definition.clone();
            assert!(store_view(&mut definition, Some(&chrome), view, &none()).is_err());
            assert_eq!(definition, before);
        }
        let mut view = scope_view(&definition, Some(&chrome), &none());
        remove_at(&mut view, (0, 1)).unwrap();
        store_view(&mut definition, Some(&chrome), view, &none()).unwrap();
        assert_eq!(
            labels(&scope_view(&definition, Some(&chrome), &none())),
            [("槽位0", None), ("槽位1", None), ("新标签", Some("chrome"))]
        );
    }

    #[test]
    fn scene_view_shows_slots_of_scenes_it_implies_and_copies_them_on_write() {
        let scenes = crate::scenes::compile(
            &serde_json::from_value(serde_json::json!({
                "chrome": {"process_scope": {"allow": ["chrome"]}},
                "not-desktop": {"process_scope": {"identity": "shell_context", "deny": ["desktop"]}},
                "not-chrome": {"process_scope": {"deny": ["chrome"]}}
            }))
            .unwrap(),
            &crate::app_sets::AppSets::new(),
        )
        .unwrap();
        let mut definition = wheel(&[at(0, 0, 8)]);
        for (sector, scene) in [(2, "not-desktop"), (3, "not-chrome")] {
            definition.slots.push(WheelSlot {
                label: scene.into(),
                scene: Some(scene.into()),
                ..wheel(&[at(0, sector, 8)]).slots.remove(0)
            });
        }
        let chrome = WheelScope::Scene("chrome".into());
        // chrome 窗口必然不是桌面，因此沿用“not-desktop”的槽位；“not-chrome”不显示。
        assert_eq!(
            labels(&scope_view(&definition, Some(&chrome), &scenes)),
            [("槽位0", None), ("not-desktop", Some("not-desktop"))]
        );
        let mut view = scope_view(&definition, Some(&chrome), &scenes);
        let unchanged = definition.clone();
        store_view(&mut definition, Some(&chrome), view.clone(), &scenes).unwrap();
        assert_eq!(definition, unchanged);
        view.slots[1].label = "窗口调整".into();
        store_view(&mut definition, Some(&chrome), view, &scenes).unwrap();
        definition.validate().unwrap();
        assert_eq!(
            labels(&definition),
            [
                ("槽位0", None),
                ("not-desktop", Some("not-desktop")),
                ("not-chrome", Some("not-chrome")),
                ("窗口调整", Some("chrome"))
            ]
        );
        let mut view = scope_view(
            &definition,
            Some(&WheelScope::Scene("not-desktop".into())),
            &scenes,
        );
        assert_eq!(
            labels(&view),
            [("槽位0", None), ("not-desktop", Some("not-desktop"))]
        );
        remove_at(&mut view, (0, 2)).unwrap();
        store_view(
            &mut definition,
            Some(&WheelScope::Scene("not-desktop".into())),
            view,
            &scenes,
        )
        .unwrap();
        assert_eq!(definition.slots.len(), 3);
    }

    #[test]
    fn shared_edits_keep_scene_slots_and_carry_ring_geometry_to_them() {
        let mut definition = wheel(&[at(0, 0, 8), at(0, 1, 8)]);
        definition.slots.push(WheelSlot {
            scene: Some("chrome".into()),
            ..wheel(&[at(0, 5, 8)]).slots.remove(0)
        });
        let mut view = scope_view(&definition, None, &none());
        set_ring_layout(&mut view, 0, 12, true).unwrap();
        store_view(&mut definition, None, view, &none()).unwrap();
        definition.validate().unwrap();
        assert_eq!(definition.slots.len(), 3);
        assert_eq!(
            definition.slots[2].position,
            Some(WheelPosition {
                ring: 0,
                sector: 5,
                sectors: 12,
                half_step: true,
            })
        );
        let mut view = scope_view(&definition, None, &none());
        set_ring_layout(&mut view, 0, 4, false).unwrap();
        let before = definition.clone();
        assert!(store_view(&mut definition, None, view, &none())
            .unwrap_err()
            .contains("场景 chrome"));
        assert_eq!(definition, before);
    }

    #[test]
    fn presets_parse() {
        for (_, preset) in &WHEEL_PRESETS {
            preset_action(preset);
        }
    }

    #[test]
    fn selection_presets_read_the_original_target_without_a_clipboard_step() {
        use crate::selection_actions::SelectionAction;
        assert_eq!(
            preset_action(&Preset::SearchSelection),
            ActionSpec::Selection(SelectionAction::search())
        );
        assert_eq!(
            preset_action(&Preset::OpenSelection),
            ActionSpec::Selection(SelectionAction::OpenLinks {})
        );
    }

    #[test]
    fn browser_starter_is_an_independent_layout_with_four_shortcuts() {
        let mut wheel = Wheels::default().wheels.remove(0);
        let original = wheel.slots.clone();
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        wheel.app_overrides[0].slots = browser_slots();
        wheel.validate().unwrap();
        let view = scope_view(&wheel, Some(&WheelScope::App("chrome.exe".into())), &none());
        for (index, keys) in ["Ctrl+T", "Alt+Right", "Ctrl+W", "Alt+Left"]
            .iter()
            .enumerate()
        {
            let slot = &view.slots[slot_at(&view, 0, index as u8).unwrap()];
            assert_eq!(
                slot.action,
                ActionSpec::SendShortcut(ShortcutAction::parse(keys).unwrap())
            );
        }
        assert_eq!(wheel.slots, original);
    }

    #[test]
    fn ring_layout_applies_to_whole_ring_and_refuses_to_drop_slots() {
        let mut wheel = wheel(&[at(0, 6, 8), at(0, 1, 8), at(1, 0, 16)]);
        assert!(set_ring_layout(&mut wheel, 0, 6, false).is_err());
        set_ring_layout(&mut wheel, 0, 12, true).unwrap();
        for slot in &wheel.slots[..2] {
            let position = slot.position.unwrap();
            assert_eq!((position.sectors, position.half_step), (12, true));
        }
        assert_eq!(wheel.slots[2].position, at(1, 0, 16));
        wheel.validate().unwrap();
    }

    #[test]
    fn converting_even_layout_keeps_directions() {
        let mut wheel = wheel(&[None, None, None]);
        convert_to_positions(&mut wheel);
        let positions: Vec<_> = wheel.slots.iter().map(|slot| slot.position).collect();
        assert_eq!(positions, [at(0, 0, 3), at(0, 1, 3), at(0, 2, 3)]);
        wheel.validate().unwrap();
        assert!(place_slot(&mut wheel, 0, 0, 3).is_err());
    }
}
