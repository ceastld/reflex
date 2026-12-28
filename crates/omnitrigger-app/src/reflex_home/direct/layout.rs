//! 只转换真实应用覆盖中的旧调用。不同目标独立保存，不向通用格或场景扩散。
use super::*;
use crate::wheel_workspace::chrome_links;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Chrome,
    ChromeLink,
    Desktop,
}

impl Target {
    fn process(self) -> &'static str {
        match self {
            Self::Chrome | Self::ChromeLink => "chrome.exe",
            Self::Desktop => "@desktop",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::ChromeLink => "网页收藏",
            Self::Desktop => "桌面",
        }
    }

    fn replacement(self, label: &str) -> Option<(Self, &'static str, ActionSpec)> {
        match self {
            Self::Chrome | Self::ChromeLink if label == Verb::CollectPage.wheel_label() => Some((
                Self::ChromeLink,
                Verb::SavePageLink.wheel_label(),
                direct(Verb::SavePageLink),
            )),
            Self::Chrome | Self::ChromeLink => chrome_links::LINKS
                .into_iter()
                .chain([chrome_links::BLANK])
                .find(|choice| choice.matches(label))
                .map(|choice| (Self::Chrome, choice.label, choice.action())),
            Self::Desktop => (label == Verb::Reopen.wheel_label()).then(|| {
                (
                    Self::Desktop,
                    Verb::Reopen.wheel_label(),
                    direct(Verb::Reopen),
                )
            }),
        }
    }
}

#[derive(Clone)]
struct Replacement {
    target: Target,
    index: usize,
    name: &'static str,
    action: ActionSpec,
    id: uuid::Uuid,
}

struct LayoutPlan {
    source: WheelDefinition,
    target: Target,
    layout: usize,
    changes: Vec<Replacement>,
}

impl LayoutPlan {
    fn new(wheel: &WheelDefinition, target: Target) -> Option<Self> {
        let (layout, changes) = Self::scan(wheel, target)?;
        Some(Self {
            source: wheel.clone(),
            target,
            layout,
            changes,
        })
    }

    fn scan(wheel: &WheelDefinition, target: Target) -> Option<(usize, Vec<Replacement>)> {
        let (layout, app) = wheel
            .app_overrides
            .iter()
            .enumerate()
            .find(|(_, app)| app.process.eq_ignore_ascii_case(target.process()))?;
        let matches: Vec<_> = app
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.scene.is_none())
            .filter_map(|(index, slot)| {
                let id = legacy_id(&slot.action)?;
                let (target, name, action) = target.replacement(&slot.label)?;
                Some(Replacement {
                    target,
                    index,
                    name,
                    action,
                    id,
                })
            })
            .collect();

        // 允许同一动作在内外圈重复。不同调用指向同名操作或同一个编号指向不同操作时均跳过。
        let changes: Vec<_> = matches
            .iter()
            // 两种 Chrome 替换独立确认，但需要一起核对重复的来源编号。
            .filter(|candidate| candidate.target == target)
            .filter(|candidate| {
                !matches.iter().any(|other| {
                    if other.action == candidate.action {
                        app.slots[other.index].action != app.slots[candidate.index].action
                    } else {
                        other.id == candidate.id
                    }
                })
            })
            .cloned()
            .collect();
        (!changes.is_empty()).then_some((layout, changes))
    }

    fn len(&self) -> usize {
        self.changes.len()
    }

    fn summary(&self) -> String {
        let mut labels = Vec::new();
        for change in &self.changes {
            if !labels.contains(&change.name) {
                labels.push(change.name);
            }
        }
        let note = match self.target {
            Target::Chrome => "用浏览器连接器执行，复制会覆盖剪贴板。",
            Target::ChromeLink => chrome_links::SAVE_LINK_HINT,
            Target::Desktop => "按 EaClip 偏好重开文件夹或显示列表。",
        };
        format!("{}。{note}", labels.join("、"))
    }

    fn apply(
        &self,
        wheel: &mut WheelDefinition,
        unavailable: impl Fn(&ActionSpec) -> Option<String>,
    ) -> Result<(), String> {
        if *wheel != self.source {
            return Err("原轮盘已变化，请重新核对。".into());
        }
        for change in &self.changes {
            if let Some(reason) = unavailable(&change.action) {
                return Err(format!("「{}」不可用，整组未保存。{reason}", change.name));
            }
        }
        let slots = &mut wheel.app_overrides[self.layout].slots;
        for change in &self.changes {
            slots[change.index].action = change.action.clone();
        }
        Ok(())
    }
}

pub(super) fn desktop_routes(wheel: &WheelDefinition) -> Vec<(usize, usize, routes::Route)> {
    let Some((layout, changes)) = LayoutPlan::scan(wheel, Target::Desktop) else {
        return Vec::new();
    };
    let slots = &wheel.app_overrides[layout].slots;
    // scan 已核实桌面「重开」只有一种完整来源，异名旧格不能共用其编号。
    if slots.iter().any(|other| {
        other.label != Verb::Reopen.wheel_label() && legacy_id(&other.action) == Some(changes[0].id)
    }) {
        return Vec::new();
    }
    let has_list = slots.iter().any(|slot| {
        slot.label.trim() == Verb::ReopenList.wheel_label()
            || matches!(&slot.action, ActionSpec::Plugin(reference)
                if reference.plugin_id == crate::eaclip::ID && reference.action_id == Verb::ReopenList.id())
    });
    std::iter::once(Verb::Reopen)
        .chain((!has_list).then_some(Verb::ReopenList))
        .flat_map(|verb| {
            changes
                .iter()
                .map(move |change| (layout + 1, change.index, routes::Route::EaClip(verb)))
        })
        .collect()
}

impl Workspace {
    pub(super) fn uses_wheel(&self, wheel: &WheelDefinition) -> bool {
        self.triggers.bindings().iter().any(|binding| {
            binding.enabled && matches!(&binding.action, ActionSpec::ShowWheel(reference) if reference.wheel_id == wheel.id)
        })
    }

    fn save_direct_layout(
        &mut self,
        plan: &LayoutPlan,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.home.wheel_batch.is_some() {
            return Err("请先完成或退出当前轮盘核对。".into());
        }
        let mut next = self.wheels.clone();
        let wheel = next
            .wheels
            .iter_mut()
            .find(|w| w.id == plan.source.id && self.uses_wheel(w))
            .ok_or("轮盘或呼出组合已变化，请重新核对。")?;
        plan.apply(wheel, |action| self.action_unavailable_reason(action))?;
        self.commit_direct_wheels(next, cx)
    }

    pub(in crate::reflex_home) fn home_wheel_routes(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.test_data
            || self.wheels_error.is_some()
            || self.legacy_close_requested
            || self
                .home
                .draft
                .as_ref()
                .is_some_and(|p| self.original_clip(p).is_none())
        {
            return None;
        }
        let mut section = div().flex_none().flex().flex_col().gap(px(10.));
        let mut count = 0usize;
        let mut needs_browser = false;
        let mut needs_clip = false;
        for wheel in self
            .wheels
            .wheels
            .iter()
            .filter(|wheel| self.uses_wheel(wheel))
        {
            if let Some(plan) = self.remaining_history(wheel) {
                needs_clip = true;
                count += 1;
                section = section.child(self.history_row(plan, count, None, cx));
            }
            let chrome = self.chrome_review_entry(wheel, count, cx);
            let unified = chrome.is_some();
            if let Some(row) = chrome {
                count += 1;
                section = section.child(row);
            }
            for target in [Target::Chrome, Target::ChromeLink, Target::Desktop] {
                // 待保存的快捷键方案仍可使用原有独立入口；日常首页由 Chrome 核对页统一处理。
                if target != Target::Desktop
                    && (unified
                        || self.home.draft.is_none()
                        || crate::wheel_workspace::chrome_picker::history_trigger(
                            self.triggers.bindings(),
                            self.excluded_applications.saved(),
                            &wheel.id,
                        )
                        .is_none())
                {
                    continue;
                }
                let Some(plan) = LayoutPlan::new(wheel, target) else {
                    continue;
                };
                count += 1;
                needs_browser |= matches!(target, Target::Chrome | Target::ChromeLink);
                needs_clip |= matches!(target, Target::Desktop | Target::ChromeLink);
                let enabled = self.home.trial.is_none()
                    && !self.recording
                    && plan
                        .changes
                        .iter()
                        .all(|c| self.action_available(&c.action));
                let summary = plan.summary();
                let group = format!("{} {} 格", target.title(), plan.len());
                let apply = small(button(
                    ("replace-layout", count),
                    format!("替换{group}"),
                    Tone::Secondary,
                    enabled,
                ))
                .when(enabled, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.home.notice = Some(match this.save_direct_layout(&plan, cx) {
                            Ok(()) => format!("已原位替换{group}，原呼出组合不变。"),
                            Err(error) => error,
                        });
                        cx.notify();
                    }))
                });
                section = section.child(route_row(&wheel.name, summary, apply));
            }
            if let Some(row) = self.wheel_batch_entry(wheel, count, cx) {
                count += 1;
                section = section.child(row);
            }
            if let Some(row) = self.retirement_entry(wheel, count, cx) {
                count += 1;
                section = section.child(row);
            }
        }
        if count == 0 {
            return None;
        }
        let clip = (needs_clip && self.home.draft.is_none())
            .then(|| self.inline_eaclip_setup(cx))
            .flatten();
        let browser = needs_browser
            .then(|| self.inline_browser_setup(cx))
            .flatten();
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(16.))
                .rounded(px(12.))
                .bg(theme::rgb(theme::ROW))
                .child(detail_line(
                    "整理轮盘动作 · 保留方位和呼出组合",
                    theme::TEXT,
                ))
                .children(browser)
                .children(clip)
                .child(section),
        )
    }
}

pub(super) fn route_row(name: &str, summary: String, button: gpui::Stateful<Div>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(button.flex_none())
        .child(
            detail_line(format!("「{name}」{summary}"), theme::TEXT_SOFT)
                .min_w_0()
                .flex_1(),
        )
}
