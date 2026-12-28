//! 新增 EaClip 触发器时，给冲突的默认键提供同前缀备选。点选只改草稿。
mod candidates;
#[cfg(test)]
mod tests;

use std::{cell::RefCell, rc::Rc};

use gpui::{div, prelude::*, px, Context, Div};
use omnitrigger_core::{Activation, Button, TriggerSpec};

use crate::{
    caption,
    eaclip::Verb,
    settings::{self, ActionSpec, Binding},
    theme::{button, small, Tone},
    Page, Workspace,
};

#[derive(Default)]
pub(crate) struct Cache(RefCell<Option<Rc<Offer>>>);

struct Offer {
    verb: Verb,
    draft: TriggerSpec,
    scene: Option<String>,
    existing: Vec<TriggerSpec>,
    letters: Vec<u8>,
}

impl Offer {
    fn current(
        &self,
        bindings: &[Binding],
        draft: &TriggerSpec,
        scene: Option<&str>,
        verb: Verb,
    ) -> bool {
        self.verb == verb
            && &self.draft == draft
            && self.scene.as_deref() == scene
            && self
                .existing
                .iter()
                .eq(bindings.iter().map(|binding| &binding.spec))
    }
}

impl Workspace {
    fn alternative_verb(&self, draft: &TriggerSpec) -> Option<Verb> {
        if self.page != Page::Triggers
            || self.recording
            || self.edited_spec.is_some()
            || self.legacy_close_requested
        {
            return None;
        }
        let base = self.pending.as_ref()?;
        let ActionSpec::Plugin(reference) = &self.draft_action else {
            return None;
        };
        let verb = Verb::from_reference(reference)?;
        let default = self.plugins.default_trigger(reference, base.id).ok()?;
        (base.id == draft.id
            && draft.held == default.held
            && draft.activation == default.activation
            && base.held == default.held
            && base.activation == default.activation)
            .then_some(verb)
    }

    // 只在已经发现冲突后调用。注册检查会遍历整张表，重绘时复用同一份结果。
    fn alternative_offer(&self, draft: &TriggerSpec) -> Option<Rc<Offer>> {
        let verb = self.alternative_verb(draft)?;
        let bindings = self.triggers.bindings();
        let scene = self.draft_scene(draft);
        let mut cache = self.eaclip_alternatives.0.borrow_mut();
        if let Some(offer) = cache
            .as_ref()
            .filter(|o| o.current(bindings, draft, scene, verb))
        {
            return Some(offer.clone());
        }
        let offer = Rc::new(Offer {
            verb,
            draft: draft.clone(),
            scene: scene.map(str::to_owned),
            existing: bindings
                .iter()
                .map(|binding| binding.spec.clone())
                .collect(),
            letters: candidates::suggestions(bindings, draft, verb),
        });
        *cache = Some(offer.clone());
        Some(offer)
    }

    pub(super) fn eaclip_alternative_row(
        &self,
        draft: &TriggerSpec,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let offer = self.alternative_offer(draft)?;
        let title = offer.verb.wheel_label();
        if offer.letters.is_empty() {
            return Some(caption(format!("{title} · 暂无合适的备选，请重新录制。")));
        }
        let mut keys = div().flex().flex_wrap().gap(px(6.)).justify_center();
        for (index, &letter) in offer.letters.iter().enumerate() {
            let snapshot = offer.clone();
            keys = keys.child(
                small(button(
                    ("eaclip-alternative", index),
                    format!("CapsLock + {}", char::from(letter)),
                    Tone::Secondary,
                    true,
                ))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.fill_alternative(&snapshot, letter, cx)),
                ),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(caption(format!("{title} · 选一个填入草稿，添加后生效")))
                .child(keys),
        )
    }

    fn fill_alternative(&mut self, offer: &Rc<Offer>, letter: u8, cx: &mut Context<Self>) {
        let Some(base) = self.pending.as_ref() else {
            return;
        };
        let Ok(mut draft) = self.scoped_draft_spec(base, cx) else {
            return;
        };
        let Some(verb) = self.alternative_verb(&draft) else {
            return;
        };
        let bindings = self.triggers.bindings();
        if !offer.letters.contains(&letter)
            || !self
                .eaclip_alternatives
                .0
                .borrow()
                .as_ref()
                .is_some_and(|cached| Rc::ptr_eq(cached, offer))
            || !offer.current(bindings, &draft, self.draft_scene(base), verb)
            || settings::check_candidate(bindings, &draft).is_ok()
        {
            return;
        }
        draft.activation = Activation::Press(Button::Key(u16::from(letter)));
        if settings::check_candidate(bindings, &draft).is_err() {
            return;
        }
        if let Some(pending) = &mut self.pending {
            pending.activation = draft.activation;
        }
        self.eaclip_alternatives = Cache::default();
        self.conflict = None;
        self.status = format!(
            "已填入 CapsLock + {}，点击「添加触发器」后生效。",
            char::from(letter)
        );
        cx.notify();
    }
}
