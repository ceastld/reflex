//! 来源由当前槽位的动作确定，不读取宿主或执行命令。
use crate::{eaclip::Verb, legacy_wheel, ActionSpec};

pub(super) fn label(action: &ActionSpec, test_data: bool) -> &'static str {
    if let Some(source) = legacy_wheel::source_label(action) {
        return source;
    }
    match action {
        ActionSpec::Plugin(reference) => match Verb::from_reference(reference) {
            Some(Verb::ClipToggle | Verb::SearchToggle) if test_data => "本档历史",
            Some(_) => "EaClip",
            None => "插件",
        },
        ActionSpec::Command(_) => "程序",
        ActionSpec::Browser(_) => "连接器",
        ActionSpec::Local(_) => "本地步骤",
        _ => "Reflex",
    }
}

#[cfg(test)]
mod tests;
