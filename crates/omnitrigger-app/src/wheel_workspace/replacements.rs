mod batch;
mod catalog;
mod compare;
mod filtered;
mod inventory;
mod location;
mod overview;

use self::{
    batch::Batch,
    catalog::{Catalog, Multiplicity},
    compare::step_summary,
    location::slot_position,
    overview::{ListFilter, Preview},
};
use super::{chrome_links, preset_action, WheelScope, WHEEL_PRESETS};
use crate::{
    action_detail, button, caption, card,
    eaclip::{Verb, WHEEL_VERBS},
    execution::CommandAction,
    external_action::ExternalAction,
    local_action::LocalStep,
    plugins::PluginActionRef,
    rgb,
    scenes::CompiledScenes,
    section_title,
    settings::{ActionSpec, Binding},
    small, theme,
    wheel_scenes::WheelSlotKey,
    wheels::{WheelDefinition, WheelSlot, Wheels},
    Tone, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div, FontWeight};
use std::collections::{HashMap, HashSet};

// 分组、替换和省去使用同一个完整调用标识，不按显示名或可执行文件名合并。
type ExternalKey<'a> = (
    &'a str,
    &'a str,
    &'a [String],
    Option<&'a str>,
    Option<&'a str>,
);

fn external_key(action: &ActionSpec) -> Option<ExternalKey<'_>> {
    let ActionSpec::External(ExternalAction {
        provider,
        command:
            CommandAction {
                program,
                args,
                working_directory,
            },
        disabled_reason,
    }) = action
    else {
        return None;
    };
    Some((
        provider,
        program,
        args,
        working_directory.as_deref(),
        disabled_reason.as_deref(),
    ))
}

/// 原始布局中的序号，不能用筛选后的显示顺序或场景可能重叠的方位定位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Cell {
    layout: usize,
    slot: usize,
}

impl Cell {
    fn key(self) -> (usize, usize) {
        (self.layout, self.slot)
    }

    pub(super) fn get(self, wheel: &WheelDefinition) -> Option<(Option<&str>, &WheelSlot)> {
        if self.layout == 0 {
            return Some((None, wheel.slots.get(self.slot)?));
        }
        let app = wheel.app_overrides.get(self.layout - 1)?;
        Some((Some(&app.process), app.slots.get(self.slot)?))
    }

    pub(super) fn get_mut(self, wheel: &mut WheelDefinition) -> Option<&mut WheelSlot> {
        if self.layout == 0 {
            return wheel.slots.get_mut(self.slot);
        }
        wheel
            .app_overrides
            .get_mut(self.layout - 1)?
            .slots
            .get_mut(self.slot)
    }

    pub(super) fn runtime_key(self, wheel: &WheelDefinition) -> Option<WheelSlotKey> {
        let (layout, _) = self.get(wheel)?;
        Some(WheelSlotKey::new(wheel, layout, self.slot))
    }

    pub(super) fn description(self, wheel: &WheelDefinition) -> Option<String> {
        let (layout, slot) = self.get(wheel)?;
        Some(location::slot_location(layout, self.slot, slot))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalGroup {
    pub label: String,
    pub action: ActionSpec,
    pub count: usize,
    pub layouts: Vec<String>,
    labels: HashSet<String>,
    other_app: bool,
    scenes: HashSet<String>,
    scope: ReplacementScope,
    cells: Vec<Cell>,
    individual: bool,
}

impl ExternalGroup {
    fn new(scope: &ReplacementScope, slot: &WheelSlot) -> Self {
        Self {
            label: slot.label.clone(),
            action: slot.action.clone(),
            count: 0,
            layouts: Vec::new(),
            labels: HashSet::new(),
            other_app: false,
            scenes: HashSet::new(),
            scope: scope.clone(),
            cells: Vec::new(),
            individual: false,
        }
    }

    fn add_cell(&mut self, cell: Cell, layout: Option<&str>, slot: &WheelSlot) {
        self.cells.push(cell);
        self.count = self.cells.len();
        self.labels.insert(slot.label.trim().to_owned());
        self.other_app |= layout.is_some_and(chrome_links::is_other_app);
        if let Some(scene) = &slot.scene {
            self.scenes.insert(scene.clone());
        }
        let layout = layout.unwrap_or("通用");
        if !self.layouts.iter().any(|name| name == layout) {
            self.layouts.push(layout.to_owned());
        }
    }

    fn source_cell<'a>(
        &self,
        wheel: &'a WheelDefinition,
        cell: Cell,
    ) -> Option<(Option<&'a str>, &'a WheelSlot)> {
        let (layout, slot) = cell.get(wheel)?;
        (self.scope.includes(layout, slot)
            && matches!(slot.action, ActionSpec::External(_))
            && slot.action == self.action)
            .then_some((layout, slot))
    }

    fn for_cell(&self, wheel: &WheelDefinition, cell: Cell) -> Option<Self> {
        // 分组时按布局、原始槽位顺序追加。逐格展开不能为每一格再遍历整组。
        self.cells
            .binary_search_by_key(&cell.key(), |c| c.key())
            .ok()?;
        let (layout, slot) = self.source_cell(wheel, cell)?;
        let mut group = Self::new(&self.scope, slot);
        group.individual = true;
        group.add_cell(cell, layout, slot);
        Some(group)
    }

    /// 调用方已比对整盘快照。这里只重建本项声明的格子，其他格子可独立替换或省去。
    fn matches_source(&self, wheel: &WheelDefinition, scope: &ReplacementScope) -> bool {
        if &self.scope != scope
            || self.count != self.cells.len()
            || (self.individual && self.count != 1)
        {
            return false;
        }
        let Some((&first, rest)) = self.cells.split_first() else {
            return false;
        };
        let Some(mut actual) = self.for_cell(wheel, first) else {
            return false;
        };
        actual.individual = self.individual;
        let mut previous = first;
        for &cell in rest {
            if cell.key() <= previous.key() {
                return false;
            }
            let Some((layout, slot)) = self.source_cell(wheel, cell) else {
                return false;
            };
            actual.add_cell(cell, layout, slot);
            previous = cell;
        }
        self == &actual
    }

    // 同一项会替换范围内的全部格子，须逐个核对场景限制。
    fn excludes_chrome(&self, scenes: &CompiledScenes) -> bool {
        self.other_app
            || self
                .scenes
                .iter()
                .any(|name| chrome_links::scene_excludes_chrome(scenes, name))
    }

    fn mismatch(&self, scenes: &CompiledScenes, action: &ActionSpec) -> Option<&'static str> {
        (chrome_links::needs_chrome_page(action) && self.excludes_chrome(scenes))
            .then_some(chrome_links::PAGE_ONLY)
    }

    fn provider(&self) -> String {
        match &self.action {
            ActionSpec::External(action) => external_provider(action),
            _ => action_detail(&self.action),
        }
    }
}

fn external_provider(action: &ExternalAction) -> String {
    if action.disabled_reason.is_some() {
        format!("依赖 {} · 已停用", action.provider)
    } else {
        format!("依赖 {}", action.provider)
    }
}

fn layouts(wheel: &WheelDefinition) -> impl Iterator<Item = (Option<&str>, &[WheelSlot])> {
    std::iter::once((None, wheel.slots.as_slice())).chain(
        wheel
            .app_overrides
            .iter()
            .map(|app| (Some(app.process.as_str()), app.slots.as_slice())),
    )
}

/// 按原始配置顺序列出完全相同的动作，包括应用中的场景格。名称不参与匹配。
pub(super) fn matching_cells<'a>(
    wheel: &'a WheelDefinition,
    source: &'a ActionSpec,
) -> impl Iterator<Item = Cell> + 'a {
    layouts(wheel)
        .enumerate()
        .flat_map(move |(layout, (_, slots))| {
            slots.iter().enumerate().filter_map(move |(slot, item)| {
                (item.action == *source).then_some(Cell { layout, slot })
            })
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReplacementScope {
    Current(Option<WheelScope>),
    All,
}

impl ReplacementScope {
    /// 应用覆盖是整组布局。场景范围只包含所属布局中明确引用该场景的格子。
    fn includes(&self, layout: Option<&str>, slot: &WheelSlot) -> bool {
        match self {
            Self::All => true,
            Self::Current(None) => layout.is_none() && slot.scene.is_none(),
            Self::Current(Some(WheelScope::App(process))) => layout == Some(process.as_str()),
            Self::Current(Some(WheelScope::Scene(scene))) => {
                layout.is_none() && slot.scene.as_ref() == Some(scene)
            }
            Self::Current(Some(WheelScope::AppScene { process, name })) => {
                layout == Some(process.as_str()) && slot.scene.as_ref() == Some(name)
            }
        }
    }

    fn description(&self) -> String {
        match self {
            Self::All => "当前轮盘的全部布局，含场景格".into(),
            Self::Current(None) => "仅通用格，不含应用专用格和场景格".into(),
            Self::Current(Some(WheelScope::App(process))) => {
                format!("仅 {process} 布局，含其中的场景格")
            }
            Self::Current(Some(WheelScope::Scene(scene))) => {
                format!("仅通用布局中场景“{scene}”的专属格，沿用的格子保持不变")
            }
            Self::Current(Some(WheelScope::AppScene { process, name })) => {
                format!("仅 {process} 布局中场景“{name}”的专属格，沿用的格子保持不变")
            }
        }
    }

    /// 在分组前筛选原始槽位，避免引入范围外的名称、位置和候选。
    fn external_groups(&self, wheel: &WheelDefinition) -> Vec<ExternalGroup> {
        let mut indices = HashMap::new();
        let mut groups = Vec::new();
        for (layout_index, (layout, slots)) in layouts(wheel).enumerate() {
            for (slot_index, slot) in slots.iter().enumerate() {
                if !self.includes(layout, slot) {
                    continue;
                }
                let Some(key) = external_key(&slot.action) else {
                    continue;
                };
                let cell = Cell {
                    layout: layout_index,
                    slot: slot_index,
                };
                let index = *indices.entry(key).or_insert_with(|| {
                    groups.push(ExternalGroup::new(self, slot));
                    groups.len() - 1
                });
                groups[index].add_cell(cell, layout, slot);
            }
        }
        groups
    }

    /// 只替换同一外部调用。整份轮盘通过槽位校验后再提交改动。
    fn replace_external(
        &self,
        wheel: &mut WheelDefinition,
        source: &ActionSpec,
        replacement: &ActionSpec,
    ) -> Result<usize, String> {
        self.replace_many(wheel, &[(source, replacement)])
    }

    // 每项均匹配原来的外部调用。目标不能再是外部动作，因而不会发生连锁替换。
    fn replace_many(
        &self,
        wheel: &mut WheelDefinition,
        changes: &[(&ActionSpec, &ActionSpec)],
    ) -> Result<usize, String> {
        let mut targets = HashMap::new();
        for (index, (source, replacement)) in changes.iter().enumerate() {
            let key = external_key(source).ok_or("请选择要替换的外部动作。")?;
            if targets.insert(key, (index, *replacement)).is_some() {
                return Err("同一项外部动作只能选择一个替换目标。".into());
            }
        }
        if targets.is_empty() {
            return Err("请选择要替换的外部动作。".into());
        }
        if changes
            .iter()
            .any(|(_, replacement)| !can_copy(replacement))
        {
            return Err("请选择本地动作、内置操作、支持的 Chrome 或 EaClip 动作。".into());
        }
        let mut next = wheel.clone();
        let mut counts = vec![0; changes.len()];
        let layouts = std::iter::once((None, &mut next.slots)).chain(
            next.app_overrides
                .iter_mut()
                .map(|app| (Some(app.process.as_str()), &mut app.slots)),
        );
        for (layout, slots) in layouts {
            for slot in slots {
                if !self.includes(layout, slot) {
                    continue;
                }
                if let Some(&(index, replacement)) =
                    external_key(&slot.action).and_then(|key| targets.get(&key))
                {
                    if let Some(reason) = chrome_links::layout_mismatch(layout, replacement) {
                        return Err(reason.into());
                    }
                    slot.action.clone_from(replacement);
                    counts[index] += 1;
                }
            }
        }
        if counts.contains(&0) {
            return Err("轮盘中已找不到这个外部动作，请重新选择。".into());
        }
        next.validate()?;
        *wheel = next;
        Ok(counts.into_iter().sum())
    }
}

/// 只复用内置清单中的轮盘动作。相同 ID 的旧版本或带自定义参数的引用不作为候选。
fn eaclip_choice(action: &ActionSpec) -> Option<Verb> {
    let ActionSpec::Plugin(reference) = action else {
        return None;
    };
    Verb::from_wheel_action(reference).filter(|verb| *reference == PluginActionRef::eaclip(*verb))
}

fn eaclip_summary(verb: Verb) -> &'static str {
    match verb {
        Verb::NewNote => "空白文字草稿，选好收藏夹后手动保存。需 EaClip GPUI 0.34.13 或更新版",
        Verb::SearchFavorites => "在聚合搜索中只查找 EaClip 收藏",
        Verb::OpenFavorites => "打开 EaClip 收藏页并聚焦搜索框，可能沿用上次的文件夹",
        Verb::FileMenu => "打开 EaClip 文件菜单，在资源管理器或 Windows 桌面会附带选中路径",
        Verb::Reopen => "按 EaClip 偏好设置中的默认方式重开",
        Verb::ReopenList => "始终显示 EaClip 的重开列表，手动选择文件夹，不改变重开偏好",
        _ => chrome_links::eaclip_hint(verb).unwrap_or_else(|| verb.wheel_label()),
    }
}

// 文件路径收藏和手动收藏网址只在编辑轮盘时明确添加，不从同名格或已有动作推断。
fn replacement_verb(verb: Verb) -> bool {
    !matches!(verb, Verb::SaveSelectedFiles | Verb::SaveTypedLink)
}

// 专项菜单和剪贴板搜索只在标准名称的候选中手选。旧格的标题不能证明它的用途。
fn manual_choice_only(verb: Verb) -> bool {
    verb.is_category_menu() || verb == Verb::SearchClipboard
}

fn preset_verb(verb: Verb) -> bool {
    replacement_verb(verb) && !manual_choice_only(verb)
}

fn can_copy(action: &ActionSpec) -> bool {
    matches!(
        action,
        ActionSpec::Local(_)
            | ActionSpec::Selection(_)
            | ActionSpec::SendShortcut(_)
            | ActionSpec::Window(_)
            | ActionSpec::AdjustSystem(_)
            | ActionSpec::ShowSearch
            | ActionSpec::EditWheel {}
    ) || eaclip_choice(action).is_some_and(replacement_verb)
        || chrome_links::is_link(action)
        || chrome_links::is_blank(action)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    title: String,
    origin: String,
    from_binding: bool,
    wheel_source: Option<Box<catalog::WheelSource>>,
    action: ActionSpec,
}

/// 概览计入所有候选，可用性只统计当前布局允许的候选。这里不连接插件或试运行动作。
#[derive(Default)]
struct Offer {
    preview: Preview,
    matched: bool,
    compatible: bool,
    available: bool,
    eaclip: bool,
    connector: bool,
}

impl Offer {
    fn for_group(
        catalog: &Catalog<'_>,
        group: &ExternalGroup,
        scenes: &CompiledScenes,
        available: impl Fn(&ActionSpec) -> bool,
    ) -> Self {
        let mut offer = Self::default();
        let excludes_chrome = group.excludes_chrome(scenes);
        offer.preview = Preview::for_group(catalog, group, |action| {
            // 不适配的候选仍可查看，但不能影响其他可选方案的依赖提示。
            if excludes_chrome && chrome_links::needs_chrome_page(action) {
                offer.matched = true;
            } else {
                offer.include(action, available(action));
            }
        });
        offer
    }

    fn include(&mut self, action: &ActionSpec, available: bool) {
        self.available |= available;
        let verb = eaclip_choice(action);
        // 只提示每个候选都要求的依赖。两个可选方案的依赖不能合并成必需项。
        self.eaclip = (!self.compatible || self.eaclip) && verb.is_some();
        self.connector =
            (!self.compatible || self.connector) && chrome_links::needs_chrome_page(action);
        self.matched = true;
        self.compatible = true;
    }

    fn hint(&self, test_data: bool) -> &'static str {
        if self.matched && !self.compatible {
            return "仅限 Chrome 布局";
        }
        match (self.matched, self.available, self.eaclip, self.connector) {
            (false, ..) => "无候选",
            (_, true, ..) => "可选择",
            (_, _, true, _) if test_data => "EaClip · 测试档不可选",
            (_, _, true, true) => "需 EaClip 和连接器",
            (_, _, true, _) => "需 EaClip",
            (_, _, _, true) => "需浏览器连接器",
            _ => "暂不可选",
        }
    }
}

/// 已保存的动作优先于预设。不同位置的同一动作只列一次，同名但步骤不同则分别列出。
fn candidates(wheels: &Wheels, bindings: &[Binding], group: &ExternalGroup) -> Vec<Candidate> {
    Catalog::new(wheels, bindings).choices(group)
}

#[derive(Default)]
pub(crate) struct ReplacementPanel {
    all_layouts: bool,
    filter: ListFilter,
    inventory: Option<inventory::Inventory>,
    review: Option<Review>,
    batch: Option<Batch>,
    filtered: Option<filtered::Draft>,
}

impl ReplacementPanel {
    fn scope(&self, editor: Option<&WheelScope>) -> ReplacementScope {
        if self.all_layouts {
            ReplacementScope::All
        } else {
            ReplacementScope::Current(editor.cloned())
        }
    }

    pub(crate) fn scroll_id(&self) -> &'static str {
        if self.inventory.is_some() {
            return "wheel-inventory";
        }
        if let Some(draft) = &self.filtered {
            return draft.scroll_id();
        }
        if let Some(batch) = &self.batch {
            return batch.scroll_id();
        }
        match &self.review {
            None => self.filter.scroll_id(self.all_layouts),
            Some(review) if review.choice.is_some() => "wheel-external-confirm",
            Some(_) => "wheel-external-choices",
        }
    }
}

struct Review {
    wheel: WheelDefinition,
    group: ExternalGroup,
    choice: Option<Candidate>,
}

impl Review {
    fn apply(
        &self,
        wheels: &mut Wheels,
        index: usize,
        bindings: &[Binding],
        unavailable: impl FnOnce(&ActionSpec) -> Option<String>,
    ) -> Result<usize, String> {
        let choice = self.choice.as_ref().ok_or("请先选择替换动作。")?;
        if wheels.wheels.get(index) != Some(&self.wheel)
            || !self
                .group
                .scope
                .external_groups(&self.wheel)
                .contains(&self.group)
            || !candidates(wheels, bindings, &self.group).contains(choice)
        {
            return Err("轮盘或候选动作已更改，请返回重新选择。".into());
        }
        if let Some(reason) = unavailable(&choice.action) {
            return Err(reason);
        }
        self.group.scope.replace_external(
            &mut wheels.wheels[index],
            &self.group.action,
            &choice.action,
        )
    }
}

fn stack() -> Div {
    div()
        .w_full()
        .flex_none()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
}

fn lines(title: String, detail: String) -> Div {
    stack()
        .gap(px(3.))
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(caption(detail).w_full().overflow_hidden())
}

fn candidate_summary(choice: &Candidate, unavailable: Option<&str>) -> Div {
    let plugin = eaclip_choice(&choice.action);
    let title = match plugin {
        Some(verb) if choice.title.trim() == verb.wheel_label() => {
            format!("EaClip · {}", verb.wheel_label())
        }
        Some(verb) => format!("{} · EaClip · {}", choice.title, verb.wheel_label()),
        None if matches!(
            choice.action,
            ActionSpec::Browser(_) | ActionSpec::Selection(_)
        ) =>
        {
            action_detail(&choice.action)
        }
        None => format!("{} · {}", choice.title, action_detail(&choice.action)),
    };
    let mut item = stack()
        .gap(px(4.))
        .child(lines(title, choice.origin.clone()));
    if let Some(verb) = plugin {
        item = item.child(caption(eaclip_summary(verb)).w_full());
    }
    if chrome_links::is_link(&choice.action) {
        item = item.child(caption("读取原 Chrome 普通网页，完整网址会写入剪贴板。").w_full());
    } else if let ActionSpec::Browser(browser) = &choice.action {
        item = item.child(caption(browser.command.description()).w_full());
    }
    if let ActionSpec::Selection(action) = &choice.action {
        item = item.child(caption(action.description()).w_full());
    }
    if let ActionSpec::Local(local) = &choice.action {
        for (i, step) in local.steps.iter().enumerate() {
            item = item.child(
                caption(format!("{}. {}", i + 1, step_summary(step)))
                    .w_full()
                    .overflow_hidden(),
            );
        }
    }
    if let Some(reason) = unavailable {
        item = item.child(
            caption(reason.to_owned())
                .w_full()
                .text_color(rgb(theme::DANGER_TEXT)),
        );
    }
    item
}

impl Workspace {
    // 不同分组复用同一滚动区。进入新内容时回到顶部，返回上一级时保留原位置。
    pub(crate) fn reset_external_scroll(&self) {
        if let Some(panel) = &self.wheel_replacements {
            self.smooth_scroll.reset(panel.scroll_id());
        }
    }

    fn group_unavailable(&self, group: &ExternalGroup, action: &ActionSpec) -> Option<String> {
        group
            .mismatch(&self.wheel_scenes, action)
            .map(str::to_owned)
            .or_else(|| self.replacement_unavailable(action))
    }

    fn replacement_unavailable(&self, action: &ActionSpec) -> Option<String> {
        if self.test_data && eaclip_choice(action).is_some() {
            return Some("测试档不能使用此 EaClip 动作，请在日常配置中操作。".into());
        }
        self.action_unavailable_reason(action)
    }

    fn confirm_external_replacement(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.wheels_error.is_some() {
            return;
        }
        let Some(index) = self.selected_wheel_index() else {
            return;
        };
        let Some(panel) = &self.wheel_replacements else {
            return;
        };
        let Some(review) = &panel.review else {
            return;
        };
        if review.group.scope != panel.scope(self.wheel_scope.as_ref()) {
            self.error = Some("替换范围已改变，请返回重新选择。".into());
            cx.notify();
            return;
        }
        let next_panel = ReplacementPanel {
            all_layouts: panel.all_layouts,
            filter: panel.filter,
            ..Default::default()
        };
        let mut proposed = self.wheels.clone();
        match review.apply(&mut proposed, index, self.triggers.bindings(), |action| {
            self.group_unavailable(&review.group, action)
        }) {
            Ok(count) => {
                let from_binding = review
                    .choice
                    .as_ref()
                    .is_some_and(|choice| choice.from_binding);
                if self.commit_replacements(proposed, from_binding, cx) {
                    self.wheel_replacements = Some(next_panel);
                    self.reset_external_scroll();
                    self.status =
                        format!("已替换 {count} 个格子的外部动作，名称、位置和场景已保留。");
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(crate) fn wheel_external_panel(
        &self,
        wheel: &WheelDefinition,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(state) = &self.wheel_replacements else {
            return div();
        };
        if let Some((_, panel)) = self.filtered_wheel_panels(cx) {
            return panel;
        }
        if let Some(batch) = &state.batch {
            return self.external_batch(batch, cx);
        }
        let title = match &state.review {
            None if state.inventory.is_some() => "动作清单",
            None => "外部动作",
            Some(review) if review.choice.is_some() => "核对替换",
            Some(_) => "选择替换动作",
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(state.review.is_some(), |header| {
                header.child(
                    small(button("external-back", "返回", Tone::Ghost, true)).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(panel) = &mut this.wheel_replacements {
                                if panel
                                    .review
                                    .as_mut()
                                    .and_then(|review| review.choice.take())
                                    .is_none()
                                {
                                    panel.review = None;
                                }
                                cx.notify();
                            }
                        }),
                    ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                small(button("external-close", "关闭", Tone::Ghost, true)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.wheel_replacements = None;
                        cx.notify();
                    },
                )),
            );
        let panel = stack().gap(px(12.)).child(header);
        if let Some(review) = &state.review {
            panel.child(self.external_review(review, cx))
        } else {
            panel.child(self.external_list(wheel, state, cx))
        }
    }

    fn external_list(
        &self,
        wheel: &WheelDefinition,
        state: &ReplacementPanel,
        cx: &mut Context<Self>,
    ) -> Div {
        let scope = state.scope(self.wheel_scope.as_ref());
        let filter = state.filter;
        let current = match &self.wheel_scope {
            Some(WheelScope::App(_)) => "仅当前应用",
            Some(WheelScope::Scene(_) | WheelScope::AppScene { .. }) => "仅当前场景",
            None => "仅通用",
        };
        let mut ranges = theme::segments();
        for (id, label, all) in [
            ("external-current-layout", current, false),
            ("external-all-layouts", "全部布局", true),
        ] {
            ranges = ranges.child(
                theme::segment(id, label, state.all_layouts == all)
                    .flex_1()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(panel) = &mut this.wheel_replacements {
                            if panel.review.is_none() && panel.all_layouts != all {
                                panel.all_layouts = all;
                                panel.filter = ListFilter::All;
                                let scope = panel.scope(this.wheel_scope.as_ref());
                                if let Some(inventory) = &mut panel.inventory {
                                    inventory.set_scope(scope);
                                }
                                this.reset_external_scroll();
                                cx.notify();
                            }
                        }
                    })),
            );
        }
        let list = stack()
            .child(ranges)
            .child(caption(scope.description()).w_full());
        if let Some(inventory) = &state.inventory {
            return list.child(self.inventory_list(inventory, wheel, &scope, cx));
        }
        let groups = scope.external_groups(wheel);
        if groups.is_empty() {
            return list.child(caption("所选范围内没有外部动作。"));
        }
        let catalog = Catalog::new(&self.wheels, self.triggers.bindings());
        let offers: Vec<_> = groups
            .iter()
            .map(|group| {
                Offer::for_group(&catalog, group, &self.wheel_scenes, |action| {
                    self.replacement_unavailable(action).is_none()
                })
            })
            .collect();
        let matched = offers.iter().filter(|offer| offer.matched).count();
        let multiple = offers
            .iter()
            .filter(|offer| offer.preview.multiple())
            .count();
        let available = offers.iter().filter(|offer| offer.available).count();
        let count: usize = groups.iter().map(|group| group.count).sum();
        let mut list = list
            .child(caption(format!(
                "共 {} 项 · {count} 格 · {matched} 项有候选 · {available} 项可选",
                groups.len()
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("external-filtered", "筛选另存", Tone::Primary, true)
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| this.start_filtered_copy(cx))),
                    )
                    .when(!state.all_layouts && available >= 2, |row| {
                        row.child(
                            button("external-batch", "批量替换", Tone::Secondary, true)
                                .flex_1()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.start_external_batch(cx)),
                                ),
                        )
                    }),
            )
            .child(
                caption(if filter == ListFilter::All {
                    "筛选另存会新建轮盘，原轮盘和呼出组合不变。"
                } else {
                    "仅筛选下方列表。另存和批量替换仍按所选范围处理。"
                })
                .w_full(),
            )
            .when(matched > 0 || filter != ListFilter::All, |list| {
                list.child(self.external_filters(filter, multiple, cx))
            });
        if !offers.iter().any(|offer| filter.includes(offer)) {
            return list.child(caption("此筛选下没有动作，可切回“全部”查看。"));
        }
        for (index, (group, offer)) in groups.into_iter().zip(offers).enumerate() {
            if !filter.includes(&offer) {
                continue;
            }
            let id = wheel.id.clone();
            let hint = offer.hint(self.test_data);
            let detail = group.source_hint(wheel);
            list = list.child(
                card()
                    .id(("external-group", index as u64))
                    .flex_none()
                    .p(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(theme::ACCENT)))
                    .tooltip(theme::text_tooltip(detail.clone().into()))
                    .child(
                        stack()
                            .gap(px(4.))
                            .child(lines(
                                format!(
                                    "{}. {} · {} 格 · {hint}",
                                    index + 1,
                                    group.label,
                                    group.count
                                ),
                                detail,
                            ))
                            .when_some(offer.preview.note(), |el, note| el.child(note)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(wheel) = this.wheels.wheels.iter().find(|w| w.id == id) else {
                            return;
                        };
                        let Some(panel) = &mut this.wheel_replacements else {
                            return;
                        };
                        if this.wheel_selected.as_ref() != Some(&id)
                            || panel.scope(this.wheel_scope.as_ref()) != group.scope
                            || !group.scope.external_groups(wheel).contains(&group)
                        {
                            this.error = Some("轮盘或替换范围已更改，请重新选择。".into());
                        } else {
                            panel.review = Some(Review {
                                wheel: wheel.clone(),
                                group: group.clone(),
                                choice: None,
                            });
                            this.reset_external_scroll();
                        }
                        cx.notify();
                    })),
            );
        }
        list
    }

    fn external_review(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let group = &review.group;
        let locations = self.external_locations(review, cx);
        let mut panel = stack()
            .child(caption(group.scope.description()).w_full())
            .child(lines(
                format!("{} · {} 格", group.label, group.count),
                group.source_hint(&review.wheel),
            ));
        if let Some(choice) = &review.choice {
            let unavailable = self.group_unavailable(group, &choice.action);
            let can_edit = self.wheels_error.is_none() && !self.recording && unavailable.is_none();
            let setup = if group.mismatch(&self.wheel_scenes, &choice.action).is_none() {
                self.wheel_action_setup(&choice.action, cx)
            } else {
                None
            };
            panel = panel
                .child(section_title("将统一改为"))
                .child(
                    card()
                        .p(px(10.))
                        .child(candidate_summary(choice, unavailable.as_deref())),
                )
                .when_some(setup, |panel, setup| panel.child(setup))
                .child(caption("仅替换所列格子，保留名称、位置和场景。"))
                .child(caption(
                    if matches!(&choice.action, ActionSpec::Plugin(_)) {
                        "保存插件引用，运行时需要 EaClip。确认后不会执行。"
                    } else if chrome_links::is_link(&choice.action) {
                        "使用浏览器连接器。确认后不会读取网页或写入剪贴板。"
                    } else if chrome_links::is_blank(&choice.action) {
                        "运行时需要浏览器连接器。确认替换不会打开标签页。"
                    } else {
                        "复制的动作独立保存，确认后不会执行。"
                    },
                ))
                .child(locations)
                .child(
                    small(button(
                        "external-apply",
                        format!("确认替换 {} 格", group.count),
                        Tone::Primary,
                        can_edit,
                    ))
                    .when(can_edit, |button| {
                        button.on_click(
                            cx.listener(|this, _, _, cx| this.confirm_external_replacement(cx)),
                        )
                    }),
                );
        } else {
            let choices = candidates(&self.wheels, self.triggers.bindings(), group);
            if choices.is_empty() {
                panel = panel.child(caption("暂无候选。可在轮盘中手动更换或移除原动作。"));
            } else {
                panel = panel
                    .child(section_title("替换候选 · 点击预览"))
                    .when_some(overview::comparison(&choices), |el, note| el.child(note));
            }
            for (i, choice) in choices.into_iter().enumerate() {
                let unavailable = self.group_unavailable(group, &choice.action);
                panel = panel.child(
                    card()
                        .id(("external-choice", i as u64))
                        .flex_none()
                        .p(px(10.))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(theme::ACCENT)))
                        .tooltip(theme::text_tooltip(choice.origin.clone().into()))
                        .child(candidate_summary(&choice, unavailable.as_deref()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(review) = this
                                .wheel_replacements
                                .as_mut()
                                .and_then(|panel| panel.review.as_mut())
                            {
                                review.choice = Some(choice.clone());
                                this.reset_external_scroll();
                                cx.notify();
                            }
                        })),
                );
            }
            panel = panel.child(locations);
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcut::ShortcutAction;
    use crate::wheels::{WheelActionRef, WheelPosition};

    pub(super) fn external(arg: &str, disabled: Option<&str>) -> ActionSpec {
        ActionSpec::External(ExternalAction {
            provider: "测试工具".into(),
            command: CommandAction {
                program: std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                args: vec![arg.into()],
                working_directory: None,
            },
            disabled_reason: disabled.map(str::to_owned),
        })
    }

    fn wheel() -> WheelDefinition {
        let mut wheel = Wheels::default().wheels.remove(0);
        let slot = |label: &str, sector, action, scene| WheelSlot {
            label: label.into(),
            action,
            position: Some(WheelPosition {
                ring: 1,
                sector,
                sectors: 8,
                half_step: true,
            }),
            scene,
        };
        wheel.slots = vec![
            slot("后退", 0, external("back", None), None),
            slot("返回", 0, external("back", None), Some("browser".into())),
            slot("后退", 1, external("other", None), None),
            slot("后退", 2, external("back", Some("未安装")), None),
            slot("提示", 3, ActionSpec::Notification, None),
        ];
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        wheel.validate().unwrap();
        wheel
    }

    #[test]
    fn groups_follow_first_slot_and_distinguish_arguments_and_disabled_reasons() {
        let groups = ReplacementScope::All.external_groups(&wheel());
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].label, "后退");
        assert_eq!(groups[0].action, external("back", None));
        assert_eq!(groups[0].count, 4);
        assert_eq!(groups[0].layouts, ["通用", "chrome.exe"]);
        assert_eq!(groups[1].action, external("other", None));
        assert_eq!(groups[1].count, 2);
        assert_eq!(groups[2].action, external("back", Some("未安装")));
        assert_eq!(groups[2].count, 2);
    }

    #[test]
    fn individual_candidates_use_only_the_original_cells_label_layout_and_scene() {
        let mut wheel = wheel();
        wheel.copy_layout_to_application(None, "code.exe").unwrap();
        let chrome = Cell { layout: 1, slot: 1 };
        chrome.get_mut(&mut wheel).unwrap().label = " 网页收藏 ".into();
        let group = ReplacementScope::All.external_groups(&wheel).remove(0);
        assert!(!group.individual && group.other_app);
        assert_eq!(
            group.cells,
            [
                Cell { layout: 0, slot: 0 },
                Cell { layout: 0, slot: 1 },
                Cell { layout: 1, slot: 0 },
                chrome,
                Cell { layout: 2, slot: 0 },
                Cell { layout: 2, slot: 1 },
            ]
        );
        let page = group.for_cell(&wheel, chrome).unwrap();
        assert!(page.individual && !page.other_app);
        assert_eq!(page.count, 1);
        assert_eq!(page.cells, [chrome]);
        assert_eq!(page.cells[0].slot, 1);
        assert_eq!(page.layouts, ["chrome.exe"]);
        assert_eq!(page.scenes, HashSet::from(["browser".into()]));
        assert_eq!(page.label, " 网页收藏 ");
        assert_eq!(page.labels, HashSet::from(["网页收藏".into()]));
        let back = group.for_cell(&wheel, group.cells[0]).unwrap();
        assert!(back.scenes.is_empty());
        assert_eq!(back.layouts, ["通用"]);
        let wheels = Wheels {
            wheels: vec![wheel],
        };
        let catalog = Catalog::new(&wheels, &[]);
        assert_eq!(catalog.choices(&group).len(), 2);
        let choices = catalog.choices(&page);
        assert_eq!(choices.len(), 1);
        assert_eq!(eaclip_choice(&choices[0].action), Some(Verb::CollectPage));
        assert!(matches!(
            catalog.choices(&back)[0].action,
            ActionSpec::SendShortcut(_)
        ));
    }

    #[test]
    fn cell_checks_reject_out_of_scope_missing_repeated_or_unordered_coordinates() {
        let mut wheel = wheel();
        let scope = ReplacementScope::Current(Some(WheelScope::App("chrome.exe".into())));
        let group = scope.external_groups(&wheel).remove(0);
        assert!(group.matches_source(&wheel, &scope));
        assert!(!group.matches_source(&wheel, &ReplacementScope::All));
        for cell in [
            Cell {
                layout: usize::MAX,
                slot: 0,
            },
            Cell {
                layout: 1,
                slot: usize::MAX,
            },
        ] {
            assert!(cell.get(&wheel).is_none());
            assert!(cell.get_mut(&mut wheel).is_none());
        }
        for cell in [
            Cell { layout: 0, slot: 0 },
            Cell { layout: 1, slot: 2 },
            Cell { layout: 1, slot: 3 },
        ] {
            assert!(group.for_cell(&wheel, cell).is_none());
        }
        let mut repeated = group.clone();
        repeated.cells.push(group.cells[1]);
        repeated.count += 1;
        assert!(!repeated.matches_source(&wheel, &scope));
        let mut unordered = group.clone();
        unordered.cells.reverse();
        assert!(!unordered.matches_source(&wheel, &scope));
        let mut individual = group;
        individual.individual = true;
        assert!(!individual.matches_source(&wheel, &scope));
    }

    #[test]
    fn single_cell_source_checks_its_command_and_metadata_but_not_its_peers() {
        let wheel = wheel();
        let scope = ReplacementScope::All;
        let group = scope.external_groups(&wheel).remove(0);
        let cell = Cell { layout: 1, slot: 1 };
        let single = group.for_cell(&wheel, cell).unwrap();
        assert!(single.matches_source(&wheel, &scope));
        let mut changed = wheel.clone();
        changed.slots[0].action = ActionSpec::Notification;
        assert!(single.matches_source(&changed, &scope));
        assert!(!group.matches_source(&changed, &scope));

        for action in [
            external("other", None),
            external("back", Some("已停用")),
            ActionSpec::Notification,
        ] {
            let mut changed = wheel.clone();
            cell.get_mut(&mut changed).unwrap().action = action;
            assert!(!single.matches_source(&changed, &scope));
            assert!(group.for_cell(&changed, cell).is_none());
        }
        let mut changed = wheel.clone();
        cell.get_mut(&mut changed).unwrap().scene = None;
        assert!(!single.matches_source(&changed, &scope));
        let mut changed = wheel.clone();
        cell.get_mut(&mut changed).unwrap().label = "后退".into();
        assert!(!single.matches_source(&changed, &scope));
        let mut changed = wheel;
        changed.app_overrides[0].process = "other.exe".into();
        assert!(!single.matches_source(&changed, &scope));
    }

    #[test]
    fn selected_application_uses_its_own_labels_and_all_its_original_slots() {
        let mut wheel = wheel();
        wheel
            .copy_layout_to_application(None, "firefox.exe")
            .unwrap();
        wheel.app_overrides[0].slots[0].label = "专用".into();
        wheel.app_overrides[0].slots[1].label = "专用场景".into();
        let editor = WheelScope::App("chrome.exe".into());
        let mut panel = ReplacementPanel::default();
        let current = panel.scope(Some(&editor));
        let group = current.external_groups(&wheel).remove(0);
        assert_eq!(group.label, "专用");
        assert_eq!(
            group.labels,
            HashSet::from(["专用".into(), "专用场景".into()])
        );
        assert_eq!(group.count, 2);
        assert_eq!(group.layouts, ["chrome.exe"]);
        assert!(candidates(&Wheels::default(), &[], &group).is_empty());

        panel.all_layouts = true;
        let all = panel.scope(Some(&editor)).external_groups(&wheel).remove(0);
        assert_eq!(all.count, 6);
        assert_eq!(all.layouts, ["通用", "chrome.exe", "firefox.exe"]);
        let mut expected = wheel.clone();
        expected.app_overrides[0].slots[0].action = ActionSpec::ShowSearch;
        expected.app_overrides[0].slots[1].action = ActionSpec::ShowSearch;
        assert_eq!(
            current
                .replace_external(&mut wheel, &group.action, &ActionSpec::ShowSearch)
                .unwrap(),
            2
        );
        assert_eq!(wheel, expected);
    }

    #[test]
    fn application_scene_changes_only_its_explicit_slots_in_one_layout() {
        let mut wheel = wheel();
        wheel
            .copy_layout_to_application(None, "firefox.exe")
            .unwrap();
        let slots = &mut wheel.app_overrides[0].slots;
        slots[1].label = "专用场景".into();
        slots[2].scene = Some("another".into());
        slots[2].action = external("back", None);
        let editor = WheelScope::AppScene {
            process: "chrome.exe".into(),
            name: "browser".into(),
        };
        let scope = ReplacementPanel::default().scope(Some(&editor));
        let groups = scope.external_groups(&wheel);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(group.cells, [Cell { layout: 1, slot: 1 }]);
        assert_eq!(group.labels, HashSet::from(["专用场景".into()]));
        assert!(group.matches_source(&wheel, &scope));
        let mut expected = wheel.clone();
        expected.app_overrides[0].slots[1].action = ActionSpec::ShowSearch;
        assert_eq!(
            scope.replace_external(&mut wheel, &group.action, &ActionSpec::ShowSearch),
            Ok(1)
        );
        assert_eq!(wheel, expected);
    }

    #[test]
    fn shared_and_scene_replacements_do_not_change_inherited_or_overridden_slots() {
        for (editor, index) in [(None, 0), (Some(WheelScope::Scene("browser".into())), 1)] {
            let mut wheel = wheel();
            let scope = ReplacementPanel::default().scope(editor.as_ref());
            let group = scope.external_groups(&wheel).remove(0);
            assert_eq!(group.count, 1);
            assert_eq!(group.label, wheel.slots[index].label);
            let mut expected = wheel.clone();
            expected.slots[index].action = ActionSpec::ShowSearch;
            assert_eq!(
                scope
                    .replace_external(&mut wheel, &group.action, &ActionSpec::ShowSearch)
                    .unwrap(),
                1
            );
            assert_eq!(wheel, expected);
        }
    }

    #[test]
    fn missing_scope_does_not_expand_and_stale_counts_cannot_be_confirmed() {
        let mut wheels = Wheels {
            wheels: vec![wheel()],
        };
        let original = wheels.clone();
        for editor in [
            WheelScope::App("missing.exe".into()),
            WheelScope::Scene("missing".into()),
            WheelScope::AppScene {
                process: "missing.exe".into(),
                name: "browser".into(),
            },
            WheelScope::AppScene {
                process: "chrome.exe".into(),
                name: "missing".into(),
            },
        ] {
            let scope = ReplacementPanel::default().scope(Some(&editor));
            assert!(scope.external_groups(&wheels.wheels[0]).is_empty());
            assert!(scope
                .replace_external(
                    &mut wheels.wheels[0],
                    &external("back", None),
                    &ActionSpec::ShowSearch
                )
                .is_err());
        }
        let scope = ReplacementScope::Current(Some(WheelScope::App("chrome.exe".into())));
        let mut group = scope.external_groups(&wheels.wheels[0]).remove(0);
        let choice = candidates(&wheels, &[], &group).remove(0);
        group.count += 1;
        let review = Review {
            wheel: wheels.wheels[0].clone(),
            group,
            choice: Some(choice),
        };
        assert!(review.apply(&mut wheels, 0, &[], |_| None).is_err());
        assert_eq!(wheels, original);
    }

    fn plugin_wheel(label: &str) -> Wheels {
        let mut wheels = Wheels::default();
        let slot = &mut wheels.wheels[0].slots[0];
        slot.label = label.into();
        slot.action = external("old", None);
        wheels
    }

    #[test]
    fn an_incompatible_layout_blocks_the_whole_group_but_keeps_its_preview() {
        let scenes = CompiledScenes::default();
        for process in ["msedge.exe", "@desktop"] {
            for name in [
                "网页收藏",
                "收藏网页链接",
                "获取网址",
                "超链接md",
                "超链接两行",
                "空白页",
            ] {
                let mut wheels = plugin_wheel(name);
                let wheel = &mut wheels.wheels[0];
                wheel
                    .copy_layout_to_application(None, "Chrome.EXE")
                    .unwrap();
                wheel.copy_layout_to_application(None, process).unwrap();
                let before = wheels.clone();
                let group = ReplacementScope::All
                    .external_groups(&wheels.wheels[0])
                    .remove(0);
                assert_eq!(group.count, 3);
                let catalog = Catalog::new(&wheels, &[]);
                let offer = Offer::for_group(&catalog, &group, &scenes, |_| true);
                assert!(offer.matched && !offer.available);
                assert_eq!(offer.hint(false), "仅限 Chrome 布局");
                let choice = catalog.choices(&group).remove(0);
                assert_eq!(
                    group.mismatch(&scenes, &choice.action),
                    Some(chrome_links::PAGE_ONLY)
                );
                let review = Review {
                    wheel: wheels.wheels[0].clone(),
                    group,
                    choice: Some(choice),
                };
                // 即便界面检查失效，底层也不能只写入排在前面的通用与 Chrome 格子。
                assert_eq!(
                    review.apply(&mut wheels, 0, &[], |_| None),
                    Err(chrome_links::PAGE_ONLY.into())
                );
                assert_eq!(wheels, before);
                let scope = ReplacementScope::Current(Some(WheelScope::App("Chrome.EXE".into())));
                let chrome = scope.external_groups(&wheels.wheels[0]).remove(0);
                assert!(
                    Offer::for_group(&Catalog::new(&wheels, &[]), &chrome, &scenes, |_| true)
                        .available
                );
            }
        }
    }

    #[test]
    fn renamed_saved_actions_follow_the_destination_and_bookmarks_remain_optional() {
        let mut wheels = plugin_wheel("自定义名称");
        let wheel = &mut wheels.wheels[0];
        wheel
            .copy_layout_to_application(None, "editor.exe")
            .unwrap();
        let scope = ReplacementScope::Current(Some(WheelScope::App("editor.exe".into())));
        let group = scope.external_groups(wheel).remove(0);
        let scenes = CompiledScenes::default();
        wheel.slots[1].label = group.label.clone();
        wheel.slots[1].action = chrome_links::LINKS[0].action();
        let mut binding = crate::settings::defaults().remove(0);
        binding.message = group.label.clone();
        binding.action = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::CollectPage));
        let bindings = [binding];
        let catalog = Catalog::new(&wheels, &bindings);
        assert_eq!(catalog.choices(&group).len(), 2);
        let offer = Offer::for_group(&catalog, &group, &scenes, |_| true);
        assert_eq!(offer.hint(false), "仅限 Chrome 布局");

        let bookmarks = ActionSpec::Plugin(PluginActionRef::eaclip(Verb::Bookmarks));
        wheels.wheels[0].slots[2].label = group.label.clone();
        wheels.wheels[0].slots[2].action = bookmarks.clone();
        let catalog = Catalog::new(&wheels, &bindings);
        assert_eq!(catalog.choices(&group).len(), 3);
        assert_eq!(
            Offer::for_group(&catalog, &group, &scenes, |_| false).hint(false),
            "需 EaClip"
        );
        let offer = Offer::for_group(&catalog, &group, &scenes, |a| a == &bookmarks);
        assert_eq!(offer.hint(false), "可选择");
        assert_eq!(group.mismatch(&scenes, &bookmarks), None);
        assert_eq!(
            scope.replace_external(&mut wheels.wheels[0], &group.action, &bookmarks),
            Ok(1)
        );
    }

    #[test]
    fn open_webpage_suggests_the_native_picker_and_preserves_the_original_label() {
        let mut wheels = plugin_wheel("打开网页");
        let group = ReplacementScope::All
            .external_groups(&wheels.wheels[0])
            .remove(0);
        let mut choices = candidates(&wheels, &[], &group);
        assert_eq!(choices.len(), 1);
        let review = Review {
            wheel: wheels.wheels[0].clone(),
            group,
            choice: choices.pop(),
        };
        assert_eq!(review.apply(&mut wheels, 0, &[], |_| None), Ok(1));
        let slot = &wheels.wheels[0].slots[0];
        assert_eq!(slot.label, "打开网页");
        assert_eq!(
            slot.action,
            ActionSpec::Selection(crate::selection_actions::SelectionAction::OpenLinks {})
        );
    }

    #[test]
    fn chrome_links_match_only_known_formats_and_check_the_connector_before_replacing() {
        for (index, name) in ["获取网址", "超链接md", "超链接两行"].iter().enumerate() {
            let mut wheels = plugin_wheel(name);
            let group = ReplacementScope::All
                .external_groups(&wheels.wheels[0])
                .remove(0);
            let mut choices = candidates(&wheels, &[], &group);
            assert_eq!(choices.len(), 1);
            let expected = chrome_links::LINKS[index].action();
            assert_eq!(choices[0].action, expected);
            let review = Review {
                wheel: wheels.wheels[0].clone(),
                group,
                choice: choices.pop(),
            };
            assert!(review
                .apply(&mut wheels, 0, &[], |_| Some("连接器未安装".into()))
                .is_err());
            assert_eq!(wheels.wheels[0], review.wheel);
            assert_eq!(review.apply(&mut wheels, 0, &[], |_| None), Ok(1));
            assert_eq!(wheels.wheels[0].slots[0].action, expected);
            assert_eq!(wheels.wheels[0].slots[0].label, *name);
        }
        let mut unrelated = crate::browser_actions::BrowserAction {
            command: crate::browser_actions::BrowserCommand::CloseTab,
            profile: None,
        };
        assert!(!can_copy(&ActionSpec::Browser(unrelated.clone())));
        unrelated.command = crate::browser_actions::BrowserCommand::CopyUrl;
        unrelated.profile = Some("personal".into());
        assert!(!can_copy(&ActionSpec::Browser(unrelated)));
    }

    #[test]
    fn eaclip_candidates_require_exact_labels_and_an_available_plugin_at_confirmation() {
        for (name, verb) in [
            ("新建笔记", Verb::NewNote),
            ("搜索收藏", Verb::SearchFavorites),
            ("打开收藏", Verb::OpenFavorites),
            ("文件菜单", Verb::FileMenu),
            ("书签菜单", Verb::Bookmarks),
            ("重开", Verb::Reopen),
            ("选中收藏", Verb::CollectSelection),
            ("复制选区收藏", Verb::CollectCopy),
            ("网页收藏", Verb::CollectPage),
            ("收藏网页链接", Verb::SavePageLink),
            ("收藏选中网址", Verb::SaveSelectedLink),
            ("重开列表", Verb::ReopenList),
            ("打开剪贴板历史", Verb::ClipShow),
            ("剪贴板菜单", Verb::ClipboardMenu),
            ("窗口菜单", Verb::WindowMenu),
            ("搜索剪贴板", Verb::SearchClipboard),
            ("文本菜单", Verb::TextMenu),
        ] {
            let mut wheels = plugin_wheel(name);
            let original = wheels.clone();
            let group = ReplacementScope::All
                .external_groups(&wheels.wheels[0])
                .remove(0);
            let mut choices = candidates(&wheels, &[], &group);
            assert_eq!(choices.len(), 1, "{name}");
            let expected = ActionSpec::Plugin(PluginActionRef::eaclip(verb));
            assert_eq!(choices[0].action, expected);
            let review = Review {
                wheel: wheels.wheels[0].clone(),
                group,
                choice: choices.pop(),
            };
            let blocked = review.apply(&mut wheels, 0, &[], |action| {
                assert_eq!(action, &expected);
                Some("EaClip 已停用".into())
            });
            assert_eq!(blocked, Err("EaClip 已停用".into()));
            assert_eq!(wheels, original);
            assert_eq!(review.apply(&mut wheels, 0, &[], |_| None).unwrap(), 1);
            assert_eq!(wheels.wheels[0].slots[0].action, expected);
        }
        for label in [
            "重开其他窗口",
            "云笔记",
            "同步笔记",
            "新建笔记并分享",
            "剪贴板",
            "剪贴板历史",
            "切换剪贴板历史",
            "剪贴板菜单设置",
            "切换窗口菜单",
            "剪贴板搜索",
            "文本菜单设置",
        ] {
            let wheels = plugin_wheel(label);
            let group = ReplacementScope::All
                .external_groups(&wheels.wheels[0])
                .remove(0);
            assert!(candidates(&wheels, &[], &group).is_empty(), "{label}");
        }
    }

    #[test]
    fn saved_eaclip_entries_are_deduplicated_and_other_plugin_calls_are_excluded() {
        let mut wheels = plugin_wheel("文件菜单");
        let group = ReplacementScope::All
            .external_groups(&wheels.wheels[0])
            .remove(0);
        let reference = PluginActionRef::eaclip(Verb::FileMenu);
        let mut binding = crate::settings::defaults().remove(0);
        binding.message = "文件菜单".into();
        binding.action = ActionSpec::Plugin(reference.clone());
        let bindings = [binding];
        let choices = candidates(&wheels, &bindings, &group);
        assert_eq!(choices.len(), 1);
        assert!(choices[0].origin.starts_with("触发器"));
        wheels.wheels[0].slots[1].label = "文件菜单".into();
        wheels.wheels[0].slots[1].action = bindings[0].action.clone();
        let choices = candidates(&wheels, &bindings, &group);
        assert_eq!(choices.len(), 1);
        assert!(choices[0].origin.starts_with("轮盘"));

        let mut altered = reference.clone();
        altered.parameters.insert("line".into(), "other".into());
        let mut outdated = reference;
        outdated.action_version += 1;
        for other in [
            altered,
            outdated,
            PluginActionRef::eaclip(Verb::ClipToggle),
            PluginActionRef::eaclip(Verb::SearchToggle),
            PluginActionRef::inspector(),
        ] {
            wheels.wheels[0].slots[1].action = ActionSpec::Plugin(other);
            let choices = candidates(&wheels, &[], &group);
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].action, bindings[0].action);
            assert_eq!(choices[0].origin, "EaClip 插件");
        }
    }

    fn search(host: &str) -> ActionSpec {
        ActionSpec::Local(crate::local_action::LocalAction {
            version: 1,
            steps: vec![LocalStep::WebSearch {
                url: format!("https://{host}/find?private=sample&q=%s"),
                query: "查询内容".into(),
            }],
        })
    }

    #[test]
    fn same_name_choices_keep_distinct_search_targets_and_hide_parameters() {
        let mut source = wheel();
        source.slots[0].label = "搜索选中".into();
        let mut one = Wheels::default().wheels.remove(0);
        one.id = "work".into();
        one.slots[0].label = "搜索选中".into();
        one.slots[0].action = search("one.example");
        one.copy_layout_to_application(None, "chrome.exe").unwrap();
        let mut two = one.clone();
        two.id = "personal".into();
        two.slots[0].action = search("two.example");
        let wheels = Wheels {
            wheels: vec![source, one, two],
        };
        let group = &ReplacementScope::All.external_groups(&wheels.wheels[0])[0];
        let choices = candidates(&wheels, &[], group);
        assert_eq!(choices[0].action, search("one.example"));
        assert_eq!(choices[1].action, search("two.example"));
        assert_ne!(choices[0].origin, choices[1].origin);
        assert_eq!(choices[2].origin, "内置预设");
        assert_eq!(
            choices
                .iter()
                .filter(|choice| choice.action == search("one.example"))
                .count(),
            1
        );
        let ActionSpec::Local(local) = &choices[0].action else {
            panic!("预期优先展示已保存的本地动作");
        };
        assert_eq!(step_summary(&local.steps[0]), "网页搜索 · one.example");
        let review = Review {
            wheel: wheels.wheels[0].clone(),
            group: group.clone(),
            choice: Some(choices[1].clone()),
        };
        let mut proposed = wheels.clone();
        proposed.wheels[2].slots[0].action = search("edited.example");
        assert!(review.apply(&mut proposed, 0, &[], |_| None).is_err());
        proposed.wheels[2] = wheels.wheels[2].clone();
        assert_eq!(review.apply(&mut proposed, 0, &[], |_| None).unwrap(), 4);
        assert_eq!(proposed.wheels[0].slots[0].action, search("two.example"));
        assert_eq!(proposed.wheels[1..], wheels.wheels[1..]);
    }

    #[test]
    fn a_review_rechecks_the_binding_and_the_exact_target_before_copying() {
        let mut wheels = Wheels::default();
        wheels.wheels[0].id = "other".into();
        wheels.wheels.push(wheel());
        let original = wheels.clone();
        let mut bindings = crate::settings::defaults();
        bindings[0].message = "返回".into();
        bindings[0].action = search("saved.example");
        let group = ReplacementScope::All
            .external_groups(&wheels.wheels[1])
            .remove(0);
        let choice = candidates(&wheels, &bindings, &group).remove(0);
        assert_eq!(choice.action, bindings[0].action);
        let review = Review {
            wheel: wheels.wheels[1].clone(),
            group,
            choice: Some(choice),
        };
        assert!(review.apply(&mut wheels, 0, &bindings, |_| None).is_err());
        assert!(review.apply(&mut wheels, 1, &[], |_| None).is_err());
        assert_eq!(wheels, original);
        let mut changed = original.clone();
        changed.wheels[1].app_overrides[0].slots[0].label = "新名称".into();
        assert!(review.apply(&mut changed, 1, &bindings, |_| None).is_err());
        assert_eq!(
            review.apply(&mut wheels, 1, &bindings, |_| None).unwrap(),
            4
        );
        assert_eq!(wheels.wheels[0], original.wheels[0]);
        assert_eq!(wheels.wheels[1].slots[0].action, search("saved.example"));
    }

    #[test]
    fn replacement_preserves_scene_positions_labels_and_unrelated_actions() {
        let mut wheel = wheel();
        let mut expected = wheel.clone();
        let replacement = ActionSpec::SendShortcut(ShortcutAction::parse("Alt+Left").unwrap());
        for slots in [&mut expected.slots, &mut expected.app_overrides[0].slots] {
            slots[0].action = replacement.clone();
            slots[1].action = replacement.clone();
        }
        let source = external("back", None);
        assert_eq!(
            ReplacementScope::All
                .replace_external(&mut wheel, &source, &replacement)
                .unwrap(),
            4
        );
        assert_eq!(wheel, expected);
        assert!(ReplacementScope::All
            .replace_external(&mut wheel, &source, &replacement)
            .is_err());
        assert_eq!(wheel, expected);
    }

    #[test]
    fn rejected_replacements_leave_all_layouts_untouched() {
        let mut wheel = wheel();
        let original = wheel.clone();
        let source = external("back", None);
        for replacement in [
            external("other", None),
            ActionSpec::Command(CommandAction {
                program: "notepad.exe".into(),
                args: vec![],
                working_directory: None,
            }),
            ActionSpec::ShowPanel,
            ActionSpec::ShowWheel(WheelActionRef {
                wheel_id: wheel.id.clone(),
            }),
            ActionSpec::SendShortcut(ShortcutAction::new(Vec::new())),
        ] {
            assert!(ReplacementScope::All
                .replace_external(&mut wheel, &source, &replacement)
                .is_err());
            assert_eq!(wheel, original);
        }
        assert!(ReplacementScope::All
            .replace_external(
                &mut wheel,
                &ActionSpec::Notification,
                &ActionSpec::ShowSearch
            )
            .is_err());
        assert_eq!(wheel, original);
    }
}
