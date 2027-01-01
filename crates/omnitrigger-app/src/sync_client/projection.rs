use crate::{
    appearance::{self, Mode},
    eaclip::Verb,
    plugins::PluginActionRef,
    settings::{self, ActionSpec, Binding, TriggerConfiguration},
    shortcut::ShortcutAction,
};
use omnitrigger_core::{ExcludedApplications, GestureShape};
use omnitrigger_sync::{
    Activation, BuiltInAction, Collection, Theme, Trigger, WorkspaceData, MAX_MESSAGE_BYTES,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use uuid::Uuid;

#[cfg(test)]
mod tests;

fn gesture_action(action: &ActionSpec) -> Option<BuiltInAction> {
    use BuiltInAction::*;
    Some(match action {
        ActionSpec::SendShortcut(shortcut) if shortcut.timing.is_default() => {
            match shortcut.keys.as_slice() {
                [162, 67] => Copy,
                [162, 86] => Paste,
                [8] => Backspace,
                _ => return None,
            }
        }
        // 必须匹配内置清单中的完整引用，包括动作版本及空参数。
        ActionSpec::Plugin(reference) => match Verb::from_reference(reference)? {
            Verb::ClipToggle => ClipToggle,
            Verb::ClipShow => ClipShow,
            Verb::SearchToggle => SearchToggle,
            Verb::FileMenu => FileMenu,
            Verb::ClipboardMenu => ClipboardMenu,
            Verb::WindowMenu => WindowMenu,
            Verb::TextMenu => TextMenu,
            Verb::SearchClipboard => SearchClipboard,
            _ => return None,
        },
        _ => return None,
    })
}

fn portable(binding: &Binding, collection: Collection) -> Option<Trigger> {
    let spec = &binding.spec;
    let gesture = matches!(
        spec.activation,
        omnitrigger_core::Activation::Gesture { .. }
    );
    if gesture != (collection == Collection::Gestures)
        || spec.pointer_scope != Default::default()
        || spec.process_scope != Default::default()
        || spec.keyboard != Default::default()
        || spec.wheel != Default::default()
        || !spec.conditions.is_empty()
        || binding.context != Default::default()
        || binding.message.len() > MAX_MESSAGE_BYTES
        || binding.message.contains('\0')
    {
        return None;
    }
    Some(Trigger {
        held: spec.held.iter().copied().map(Into::into).collect(),
        activation: Activation::try_from(spec.activation).ok()?,
        message: binding.message.clone(),
        enabled: binding.enabled,
        action: match &binding.action {
            ActionSpec::Notification => BuiltInAction::Notification,
            ActionSpec::ShowPanel => BuiltInAction::ShowPanel,
            ActionSpec::ShowSearch => BuiltInAction::ShowSearch,
            action if gesture => gesture_action(action)?,
            _ => return None,
        },
    })
}

pub(super) fn is_portable_gesture(binding: &Binding) -> bool {
    portable(binding, Collection::Gestures).is_some()
}

fn binding(id: u64, trigger: &Trigger) -> Binding {
    use BuiltInAction::*;
    let shortcut = |keys| ActionSpec::SendShortcut(ShortcutAction::new(keys));
    let menu = |verb| ActionSpec::Plugin(PluginActionRef::eaclip(verb));
    Binding {
        spec: trigger.spec(id),
        message: trigger.message.clone(),
        enabled: trigger.enabled,
        action: match trigger.action {
            Notification => ActionSpec::Notification,
            ShowPanel => ActionSpec::ShowPanel,
            ShowSearch => ActionSpec::ShowSearch,
            Copy => shortcut(vec![162, 67]),
            Paste => shortcut(vec![162, 86]),
            Backspace => shortcut(vec![8]),
            ClipToggle => menu(Verb::ClipToggle),
            ClipShow => menu(Verb::ClipShow),
            SearchToggle => menu(Verb::SearchToggle),
            FileMenu => menu(Verb::FileMenu),
            ClipboardMenu => menu(Verb::ClipboardMenu),
            WindowMenu => menu(Verb::WindowMenu),
            TextMenu => menu(Verb::TextMenu),
            SearchClipboard => menu(Verb::SearchClipboard),
        },
        context: Default::default(),
    }
}

pub(super) fn action_label(action: BuiltInAction) -> &'static str {
    use BuiltInAction::*;
    match action {
        Notification => "通知",
        ShowPanel => "触发面板",
        ShowSearch => "快速搜索",
        Copy => "复制 · Ctrl+C",
        Paste => "粘贴 · Ctrl+V",
        Backspace => "退格 · Backspace",
        ClipToggle => "EaClip · 剪贴板历史",
        ClipShow => "EaClip · 打开剪贴板历史",
        SearchToggle => "EaClip · 聚合搜索",
        FileMenu => "EaClip · 文件菜单",
        ClipboardMenu => "EaClip · 剪贴板菜单",
        WindowMenu => "EaClip · 窗口菜单",
        TextMenu => "EaClip · 文本菜单",
        SearchClipboard => "EaClip · 搜索剪贴板",
    }
}

// 冲突说明中按笔顺概括轨迹。展示用的方向不参与判重，也不会写回原形状。
fn stroke_hint(shape: &GestureShape) -> String {
    let points = shape.points();
    let mut hint = String::new();
    for i in (0..points.len() - 1).step_by(4) {
        let (x, y) = points[i];
        let (end_x, end_y) = points[(i + 4).min(points.len() - 1)];
        let (dx, dy) = (end_x - x, end_y - y);
        if dx == 0 && dy == 0 {
            continue;
        }
        let octant =
            (f32::from(dy).atan2(f32::from(dx)) / std::f32::consts::FRAC_PI_4).round() as i32;
        let arrow = ['→', '↘', '↓', '↙', '←', '↖', '↑', '↗'][octant.rem_euclid(8) as usize];
        if !hint.ends_with(arrow) {
            hint.push(arrow);
        }
    }
    hint
}

pub(super) fn describe(trigger: Option<&Trigger>) -> String {
    let Some(trigger) = trigger else {
        return "已删除".into();
    };
    let combo = crate::theme::caps_for(&trigger.spec(0))
        .into_iter()
        .map(|cap| match cap.gesture {
            Some(shape) => format!("{} {}", cap.label, stroke_hint(&shape)),
            None => cap.label.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" + ");
    let message: String = trigger
        .message
        .chars()
        .filter(|ch| !ch.is_control())
        .take(40)
        .collect();
    let action = action_label(trigger.action);
    let enabled = if trigger.enabled { "开启" } else { "停用" };
    format!("{combo} {action} {enabled} {message}")
        .trim_end()
        .to_owned()
}

pub(super) fn extract(
    theme: Mode,
    configuration: &TriggerConfiguration,
    ids: &mut BTreeMap<u64, Uuid>,
    base: &WorkspaceData,
    remote: &WorkspaceData,
    collection: Collection,
) -> WorkspaceData {
    let local: Vec<_> = configuration
        .bindings
        .iter()
        .filter_map(|binding| Some((binding.spec.id, portable(binding, collection)?)))
        .collect();
    // 两台设备可能同时为同一个输入分配新编号。若另一台先保存，只重试尚未
    // 进入共同版本的关联；本地已同步过的编号仍需参与云端删除和修改冲突判断。
    let mut provisional = BTreeMap::new();
    ids.retain(|id, key| {
        if base.triggers.contains_key(key) || remote.triggers.contains_key(key) {
            true
        } else {
            provisional.insert(*id, *key);
            false
        }
    });
    let mut reserved: BTreeSet<_> = ids.values().copied().collect();
    // 先为整批相同组合保留原编号，不依据动作或说明合并同一操作的不同画法。
    for (id, payload) in &local {
        if ids.contains_key(id) {
            continue;
        }
        if let Some((&key, _)) = remote.triggers.iter().find(|(key, candidate)| {
            !reserved.contains(key)
                && candidate.held == payload.held
                && candidate.activation == payload.activation
        }) {
            ids.insert(*id, key);
            reserved.insert(key);
        }
    }
    if collection == Collection::Gestures {
        associate_templates(&local, remote, &reserved, ids);
    }
    let triggers = local
        .into_iter()
        .map(|(id, payload)| {
            let key = ids
                .entry(id)
                .or_insert_with(|| provisional.remove(&id).unwrap_or_else(Uuid::new_v4));
            (*key, payload)
        })
        .collect();
    let mut data = WorkspaceData {
        triggers,
        ..Default::default()
    };
    if collection == Collection::Basic {
        data.theme = Some(match theme {
            Mode::System => Theme::System,
            Mode::Light => Theme::Light,
            Mode::Dark => Theme::Dark,
        });
        data.excluded_applications = Some(configuration.excluded_applications.names().to_vec());
    }
    data
}

// 注册视为同形的不同轨迹只有在两端都能唯一对应时才共用编号。
// 轨迹不同会留给三方合并提示冲突；歧义保留为独立记录，由整组校验阻止冲突写入。
fn associate_templates(
    local: &[(u64, Trigger)],
    remote: &WorkspaceData,
    reserved: &BTreeSet<Uuid>,
    ids: &mut BTreeMap<u64, Uuid>,
) {
    let available: Vec<_> = remote
        .triggers
        .iter()
        .filter_map(|(&key, trigger)| {
            let Activation::Gesture { shape, .. } = trigger.activation else {
                return None;
            };
            (!reserved.contains(&key)).then(|| (key, trigger.spec(0), shape))
        })
        .collect();
    let mut counts = BTreeMap::<Uuid, usize>::new();
    let mut unique = Vec::new();
    for (id, trigger) in local {
        if ids.contains_key(id) {
            continue;
        }
        let Activation::Gesture { shape, .. } = trigger.activation else {
            continue;
        };
        let spec = trigger.spec(*id);
        let mut matches = Vec::new();
        for (key, candidate, template) in &available {
            if spec.gesture_context_overlaps(candidate) == Ok(true) && shape.same_template(template)
            {
                *counts.entry(*key).or_default() += 1;
                matches.push(*key);
            }
        }
        if let [key] = matches.as_slice() {
            unique.push((*id, *key));
        }
    }
    ids.extend(unique.into_iter().filter(|(_, key)| counts[key] == 1));
}

pub(super) struct Plan {
    pub ids: BTreeMap<u64, Uuid>,
    bindings: Vec<Binding>,
    excluded: ExcludedApplications,
    theme: Mode,
}

pub(super) fn plan(
    current: &TriggerConfiguration,
    theme: Mode,
    ids: &BTreeMap<u64, Uuid>,
    data: &WorkspaceData,
    collection: Collection,
) -> Result<Plan, String> {
    collection.validate(data)?;
    let mut next_ids = BTreeMap::new();
    let mut imported = BTreeSet::new();
    let mut bindings = Vec::with_capacity(current.bindings.len());
    let mut highest = current
        .bindings
        .iter()
        .map(|binding| binding.spec.id)
        .max()
        .unwrap_or(0);
    for existing in &current.bindings {
        let id = existing.spec.id;
        if let Some(key) = ids
            .get(&id)
            .filter(|_| portable(existing, collection).is_some())
        {
            if let Some(trigger) = data.triggers.get(key) {
                next_ids.insert(id, *key);
                imported.insert(*key);
                bindings.push(binding(id, trigger));
            }
        } else {
            bindings.push(existing.clone());
        }
    }
    for (key, trigger) in data
        .triggers
        .iter()
        .filter(|(key, _)| !imported.contains(key))
    {
        highest = highest.checked_add(1).ok_or("触发器编号已用尽。")?;
        next_ids.insert(highest, *key);
        bindings.push(binding(highest, trigger));
    }
    settings::validate(&bindings)
        .map_err(|error| format!("云端触发器与本机配置冲突，请调整触发器后重试。{error}"))?;
    let excluded = match &data.excluded_applications {
        Some(excluded) => ExcludedApplications::new(excluded.clone()).map_err(|e| e.to_string())?,
        None => current.excluded_applications.clone(),
    };
    Ok(Plan {
        ids: next_ids,
        bindings,
        excluded,
        theme: match data.theme {
            Some(Theme::System) => Mode::System,
            Some(Theme::Light) => Mode::Light,
            Some(Theme::Dark) => Mode::Dark,
            None => theme,
        },
    })
}

impl Plan {
    pub(super) fn changes(&self, previous: &TriggerConfiguration, previous_theme: Mode) -> bool {
        self.bindings != previous.bindings
            || self.excluded != previous.excluded_applications
            || self.theme != previous_theme
    }

    pub(super) fn apply(
        self,
        config: &Path,
        previous: &TriggerConfiguration,
        previous_theme: Mode,
        changes: &mut super::Changes,
    ) -> Result<(), String> {
        if self.bindings != previous.bindings || self.excluded != previous.excluded_applications {
            settings::save_synced_configuration(config, previous, &self.bindings, &self.excluded)
                .map_err(|error| error.message())?;
            changes.configuration = true;
        }
        if self.theme != previous_theme {
            appearance::save_synced(config, previous_theme, self.theme)?;
            changes.theme = true;
        }
        Ok(())
    }
}
