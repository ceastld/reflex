use super::{preset_action, WHEEL_PRESETS};
use crate::{
    action_detail, button, caption, card,
    eaclip::{Verb, WHEEL_VERBS},
    execution::CommandAction,
    external_action::ExternalAction,
    local_action::LocalStep,
    plugins::PluginActionRef,
    rgb, section_title,
    settings::{ActionSpec, Binding},
    small, theme,
    wheels::{WheelDefinition, WheelSlot, Wheels},
    Tone, Workspace,
};
use gpui::{div, prelude::*, px, Context, Div, FontWeight};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalGroup {
    pub label: String,
    pub action: ActionSpec,
    pub count: usize,
    pub layouts: Vec<String>,
    labels: HashSet<String>,
}

impl ExternalGroup {
    fn provider(&self) -> String {
        match &self.action {
            ActionSpec::External(action) if action.disabled_reason.is_some() => {
                format!("依赖 {} · 已停用", action.provider)
            }
            ActionSpec::External(action) => format!("依赖 {}", action.provider),
            _ => action_detail(&self.action),
        }
    }
}

fn layouts(wheel: &WheelDefinition) -> impl Iterator<Item = (&str, &[WheelSlot])> {
    std::iter::once(("通用", wheel.slots.as_slice())).chain(
        wheel
            .app_overrides
            .iter()
            .map(|app| (app.process.as_str(), app.slots.as_slice())),
    )
}

/// 依次扫描通用和各应用布局的原始槽位，包含被场景覆盖和仅在场景中出现的动作。
pub(crate) fn external_groups(wheel: &WheelDefinition) -> Vec<ExternalGroup> {
    let mut indices = HashMap::new();
    let mut groups = Vec::new();
    for (layout, slots) in layouts(wheel) {
        for slot in slots {
            // 用全部字段作为索引，避免逐一比较大批不同的命令。名称只用于展示。
            let ActionSpec::External(ExternalAction {
                provider,
                command:
                    CommandAction {
                        program,
                        args,
                        working_directory,
                    },
                disabled_reason,
            }) = &slot.action
            else {
                continue;
            };
            let key = (provider, program, args, working_directory, disabled_reason);
            let index = *indices.entry(key).or_insert_with(|| {
                groups.push(ExternalGroup {
                    label: slot.label.clone(),
                    action: slot.action.clone(),
                    count: 0,
                    layouts: Vec::new(),
                    labels: HashSet::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[index];
            group.count += 1;
            group.labels.insert(slot.label.trim().to_owned());
            if !group.layouts.iter().any(|name| name == layout) {
                group.layouts.push(layout.to_owned());
            }
        }
    }
    groups
}

/// 只替换同一外部调用。整份轮盘通过槽位校验后再提交改动。
pub(crate) fn replace_external(
    wheel: &mut WheelDefinition,
    source: &ActionSpec,
    replacement: &ActionSpec,
) -> Result<usize, String> {
    if !matches!(source, ActionSpec::External(_)) {
        return Err("请选择要替换的外部动作。".into());
    }
    if !can_copy(replacement) {
        return Err("请选择本地动作、内置操作或支持的 EaClip 动作。".into());
    }
    let mut next = wheel.clone();
    let mut count = 0;
    for slot in next
        .slots
        .iter_mut()
        .chain(next.app_overrides.iter_mut().flat_map(|app| &mut app.slots))
    {
        if &slot.action == source {
            slot.action.clone_from(replacement);
            count += 1;
        }
    }
    if count == 0 {
        return Err("轮盘中已找不到这个外部动作，请重新选择。".into());
    }
    next.validate()?;
    *wheel = next;
    Ok(count)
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
        Verb::FileMenu => "打开 EaClip 文件菜单，在资源管理器中会附带选中路径",
        Verb::Bookmarks => "打开 EaClip 书签菜单",
        Verb::Reopen => "按 EaClip 偏好设置中的默认方式重开",
        Verb::CollectSelection => "将选中文本交给 EaClip，核对后保存",
        Verb::CollectPage => {
            "通过浏览器连接器将 Chrome 普通网页的标题和网址交给 EaClip，核对文字草稿后保存"
        }
        _ => verb.wheel_label(),
    }
}

fn can_copy(action: &ActionSpec) -> bool {
    matches!(
        action,
        ActionSpec::Local(_)
            | ActionSpec::SendShortcut(_)
            | ActionSpec::Window(_)
            | ActionSpec::AdjustSystem(_)
            | ActionSpec::ShowSearch
    ) || eaclip_choice(action).is_some()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    title: String,
    origin: String,
    action: ActionSpec,
}

/// 已保存的动作优先于预设。不同位置的同一动作只列一次，同名但步骤不同则分别列出。
fn candidates(wheels: &Wheels, bindings: &[Binding], group: &ExternalGroup) -> Vec<Candidate> {
    let mut choices = Vec::<Candidate>::new();
    let mut add = |label: &str, action: &ActionSpec, origin: String| {
        if !choices.iter().any(|choice| choice.action == *action) {
            choices.push(Candidate {
                title: label.to_owned(),
                origin,
                action: action.clone(),
            });
        }
    };
    for (index, wheel) in wheels.wheels.iter().enumerate() {
        for (layout, slots) in layouts(wheel) {
            for (slot_index, slot) in slots.iter().enumerate() {
                if can_copy(&slot.action) && group.labels.contains(slot.label.trim()) {
                    add(
                        &slot.label,
                        &slot.action,
                        format!(
                            "轮盘 {} · {} · {layout} · 槽位 {}",
                            index + 1,
                            wheel.name,
                            slot_index + 1
                        ),
                    );
                }
            }
        }
    }
    for binding in bindings {
        if can_copy(&binding.action) && group.labels.contains(binding.message.trim()) {
            add(
                &binding.message,
                &binding.action,
                format!("触发器 #{}", binding.spec.id),
            );
        }
    }
    for (label, preset) in &WHEEL_PRESETS {
        if group.labels.contains(*label) {
            add(label, &preset_action(preset), "内置预设".into());
        }
    }
    for verb in WHEEL_VERBS {
        let label = verb.wheel_label();
        if group.labels.contains(label) {
            add(
                label,
                &ActionSpec::Plugin(PluginActionRef::eaclip(verb)),
                "EaClip 插件".into(),
            );
        }
    }
    choices
}

fn step_summary(step: &LocalStep) -> String {
    if let LocalStep::WebSearch { url, .. } = step {
        if let Ok(target) = url::Url::parse(url) {
            if let Some(host) = target.host_str() {
                return format!("网页搜索 · {host}");
            }
        }
    }
    step.description()
}

#[derive(Default)]
pub(crate) struct ReplacementPanel {
    matching_only: bool,
    review: Option<Review>,
}

impl ReplacementPanel {
    pub(crate) fn scroll_id(&self) -> &'static str {
        match &self.review {
            None if self.matching_only => "wheel-external-matches",
            None => "wheel-external-list",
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
            || !candidates(wheels, bindings, &self.group).contains(choice)
        {
            return Err("轮盘或候选动作已更改，请返回重新选择。".into());
        }
        if let Some(reason) = unavailable(&choice.action) {
            return Err(reason);
        }
        replace_external(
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
        None => format!("{} · {}", choice.title, action_detail(&choice.action)),
    };
    let mut item = stack()
        .gap(px(4.))
        .child(lines(title, choice.origin.clone()));
    if let Some(verb) = plugin {
        item = item.child(caption(eaclip_summary(verb)).w_full());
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
        let Some(review) = self
            .wheel_replacements
            .as_ref()
            .and_then(|panel| panel.review.as_ref())
        else {
            return;
        };
        let mut proposed = self.wheels.clone();
        match review.apply(&mut proposed, index, self.triggers.bindings(), |action| {
            self.replacement_unavailable(action)
        }) {
            Ok(count) => {
                if self.commit_wheels(proposed, cx) {
                    self.wheel_replacements = Some(ReplacementPanel::default());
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
        let title = match &state.review {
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
            panel.child(self.external_list(wheel, state.matching_only, cx))
        }
    }

    fn external_list(
        &self,
        wheel: &WheelDefinition,
        matching_only: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let groups = external_groups(wheel);
        if groups.is_empty() {
            return caption("这个轮盘已没有外部动作。");
        }
        let mut names: HashSet<_> = self
            .wheels
            .wheels
            .iter()
            .flat_map(layouts)
            .flat_map(|(_, slots)| slots)
            .filter(|slot| can_copy(&slot.action))
            .map(|slot| slot.label.trim())
            .chain(
                self.triggers
                    .bindings()
                    .iter()
                    .filter(|binding| can_copy(&binding.action))
                    .map(|binding| binding.message.trim()),
            )
            .chain(WHEEL_PRESETS.iter().map(|(name, _)| *name))
            .collect();
        for verb in WHEEL_VERBS {
            names.insert(verb.wheel_label());
        }
        let matches = |group: &ExternalGroup| {
            group
                .labels
                .iter()
                .any(|label| names.contains(label.as_str()))
        };
        let available = groups.iter().filter(|group| matches(group)).count();
        let count: usize = groups.iter().map(|group| group.count).sum();
        let mut list = stack()
            .child(caption(format!(
                "全部布局共 {} 项 · {count} 格 · {available} 项有同名候选",
                groups.len()
            )))
            .when(available > 0 || matching_only, |list| {
                list.child(
                    small(button(
                        "external-filter",
                        if matching_only {
                            "查看全部"
                        } else {
                            "只看有同名候选的动作"
                        },
                        Tone::Secondary,
                        true,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(panel) = &mut this.wheel_replacements {
                            panel.matching_only = !panel.matching_only;
                            cx.notify();
                        }
                    })),
                )
            });
        for (index, group) in groups.into_iter().enumerate() {
            let matched = matches(&group);
            if matching_only && !matched {
                continue;
            }
            let id = wheel.id.clone();
            let hint = if matched { " · 有候选" } else { "" };
            let detail = format!("{} · {}", group.provider(), group.layouts.join("、"));
            list = list.child(
                card()
                    .id(("external-group", index as u64))
                    .flex_none()
                    .p(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(theme::ACCENT)))
                    .tooltip(theme::text_tooltip(detail.clone().into()))
                    .child(lines(
                        format!("{}. {} · {} 格{hint}", index + 1, group.label, group.count),
                        detail,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(wheel) = this.wheels.wheels.iter().find(|w| w.id == id) else {
                            return;
                        };
                        if this.wheel_selected.as_ref() != Some(&id)
                            || !external_groups(wheel).contains(&group)
                        {
                            this.error = Some("轮盘已更改，请重新选择。".into());
                        } else if let Some(panel) = &mut this.wheel_replacements {
                            panel.review = Some(Review {
                                wheel: wheel.clone(),
                                group: group.clone(),
                                choice: None,
                            });
                        }
                        cx.notify();
                    })),
            );
        }
        list
    }

    fn external_review(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let group = &review.group;
        let mut panel = stack().child(lines(
            format!("{} · {} 格", group.label, group.count),
            group.provider(),
        ));
        if let Some(choice) = &review.choice {
            let unavailable = self.replacement_unavailable(&choice.action);
            let can_edit = self.wheels_error.is_none() && !self.recording && unavailable.is_none();
            panel = panel
                .child(section_title("将统一改为"))
                .child(
                    card()
                        .p(px(10.))
                        .child(candidate_summary(choice, unavailable.as_deref())),
                )
                .child(caption("仅修改这个轮盘，保留格子名称、位置和场景。"))
                .child(caption(
                    if matches!(&choice.action, ActionSpec::Plugin(_)) {
                        "保存插件引用，运行时需要 EaClip。确认后不会执行。"
                    } else {
                        "复制的动作独立保存，确认后不会执行。"
                    },
                ))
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
                panel = panel.child(caption("暂无同名候选。关闭后可选择对应格子更换动作。"));
            } else {
                panel = panel
                    .child(section_title("同名候选 · 点击预览"))
                    .child(caption("名称相同也可能效果不同，请核对步骤。"));
            }
            for (i, choice) in choices.into_iter().enumerate() {
                let unavailable = self.replacement_unavailable(&choice.action);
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
                                cx.notify();
                            }
                        })),
                );
            }
        }
        panel = panel.child(section_title("涉及的布局与格子"));
        for (layout, slots) in layouts(&review.wheel) {
            for (index, slot) in slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.action == group.action)
            {
                let scene = slot
                    .scene
                    .as_ref()
                    .map(|name| format!(" · 场景 {name}"))
                    .unwrap_or_default();
                panel = panel.child(
                    caption(format!(
                        "{layout} · 槽位 {} · {}{scene}",
                        index + 1,
                        slot.label
                    ))
                    .w_full()
                    .overflow_hidden(),
                );
            }
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcut::ShortcutAction;
    use crate::wheels::{WheelActionRef, WheelPosition};

    fn external(arg: &str, disabled: Option<&str>) -> ActionSpec {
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
        let groups = external_groups(&wheel());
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

    fn plugin_wheel(label: &str) -> Wheels {
        let mut wheels = Wheels::default();
        let slot = &mut wheels.wheels[0].slots[0];
        slot.label = label.into();
        slot.action = external("old", None);
        wheels
    }

    #[test]
    fn eaclip_candidates_require_exact_labels_and_an_available_plugin_at_confirmation() {
        for (name, verb) in [
            ("文件菜单", Verb::FileMenu),
            ("书签菜单", Verb::Bookmarks),
            ("重开", Verb::Reopen),
            ("选中收藏", Verb::CollectSelection),
            ("网页收藏", Verb::CollectPage),
        ] {
            let mut wheels = plugin_wheel(name);
            let original = wheels.clone();
            let group = external_groups(&wheels.wheels[0]).remove(0);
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
        let wheels = plugin_wheel("重开其他窗口");
        let group = external_groups(&wheels.wheels[0]).remove(0);
        assert!(candidates(&wheels, &[], &group).is_empty());
    }

    #[test]
    fn saved_eaclip_entries_are_deduplicated_and_other_plugin_calls_are_excluded() {
        let mut wheels = plugin_wheel("文件菜单");
        let group = external_groups(&wheels.wheels[0]).remove(0);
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
        let group = &external_groups(&wheels.wheels[0])[0];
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
        let group = external_groups(&wheels.wheels[1]).remove(0);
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
            replace_external(&mut wheel, &source, &replacement).unwrap(),
            4
        );
        assert_eq!(wheel, expected);
        assert!(replace_external(&mut wheel, &source, &replacement).is_err());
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
            assert!(replace_external(&mut wheel, &source, &replacement).is_err());
            assert_eq!(wheel, original);
        }
        assert!(replace_external(
            &mut wheel,
            &ActionSpec::Notification,
            &ActionSpec::ShowSearch
        )
        .is_err());
        assert_eq!(wheel, original);
    }
}
