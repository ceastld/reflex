//! 只识别旧独立副本的聚合搜索命令。沿用首页的核对、原子保存和撤销。
use super::*;
use crate::{eaclip::Verb, execution::local_programs, plugins::PluginActionRef};

#[cfg(test)]
mod tests;

fn daily_search() -> ActionSpec {
    ActionSpec::Plugin(PluginActionRef::eaclip(Verb::SearchToggle))
}

fn source(binding: &Binding, programs: &std::path::Path) -> Option<semver::Version> {
    match &binding.action {
        ActionSpec::Command(command) if binding.enabled => command.bound_search_version(programs),
        _ => None,
    }
}

pub(super) fn replacement(old: Option<&Binding>, new: Option<&Binding>) -> Option<semver::Version> {
    let old = old?;
    let version = source(old, &local_programs()?)?;
    let mut expected = old.clone();
    expected.action = daily_search();
    (new? == &expected).then_some(version)
}

impl Workspace {
    fn can_switch_search(&self, cx: &gpui::App) -> bool {
        !self.test_data
            && !self.mode.history_only()
            && !self.legacy_close_requested
            && self.home_idle()
            && self.home.input.read(cx).text_ref().is_empty()
    }

    fn search_request(&self, original: &Binding, cx: &gpui::App) -> Result<Request, String> {
        let stale = "原聚合搜索或当前编辑已变化，请返回重新核对。";
        if !self.can_switch_search(cx)
            || source(original, &local_programs().ok_or(stale)?).is_none()
            || self.action_running(original.spec.id)
        {
            return Err(stale.into());
        }
        let (mut live, base) = reflex::for_edit(
            &settings::path(),
            original.spec.id,
            self.triggers.bindings(),
        )?;
        if &live != original {
            return Err(stale.into());
        }
        live.action = daily_search();
        if let Some(reason) = self.action_unavailable_reason(&live.action) {
            return Err(reason);
        }
        Ok(Request {
            title: "聚合搜索改用日常 EaClip".into(),
            base: Some(base),
            changes: vec![reflex::binding_value(&live)],
        })
    }

    fn review_search_switch(&mut self, original: &Binding, cx: &mut Context<Self>) {
        match self.search_request(original, cx) {
            Ok(request) => self.stage_home(request, cx),
            Err(reason) => {
                self.home.notice = Some(reason);
                cx.notify();
            }
        }
    }

    pub(super) fn search_switch_entry(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.can_switch_search(cx) {
            return None;
        }
        let programs = local_programs()?;
        let mut found = self
            .triggers
            .bindings()
            .iter()
            .filter_map(|binding| source(binding, &programs).map(|version| (binding, version)))
            .peekable();
        found.peek()?;
        let mut card = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .bg(rgb(theme::ROW))
            .rounded(px(12.));
        let setup = self.inline_eaclip_setup(cx);
        let available = setup.is_none() && self.action_available(&daily_search());
        for (binding, version) in found {
            let id = binding.spec.id;
            let enabled = available && !self.action_running(id);
            let original = binding.clone();
            let name = format!(
                "{} · {}",
                binding.message,
                binding_context_label(binding).unwrap_or_else(|| "所有应用".into())
            );
            let review = small(button(
                ("search-switch", id),
                "核对直连…",
                Tone::Secondary,
                enabled,
            ))
            .when(enabled, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    this.review_search_switch(&original, cx);
                }))
            });
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(combo(&caps_for(&binding.spec), CapSize::Small).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                            .child(detail_line(
                                format!("聚合搜索使用 {version} 独立副本，可改用日常 EaClip。"),
                                theme::TEXT_SOFT,
                            )),
                    )
                    .child(review.flex_none()),
            );
        }
        Some(card.children(setup))
    }
}
