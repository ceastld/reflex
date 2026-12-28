//! 首页、轮盘编辑器与运行提示共用旧入口识别。这里只提供替换建议，不改变执行路径。
use crate::{eaclip::Verb, wheels::WheelSlot, ActionSpec};

pub(crate) fn legacy_id(action: &ActionSpec) -> Option<uuid::Uuid> {
    let ActionSpec::External(entry) = action else {
        return None;
    };
    let [arg] = entry.command.args.as_slice() else {
        return None;
    };
    let path = std::path::Path::new(&entry.command.program);
    if entry.disabled_reason.is_some()
        || entry.command.working_directory.is_some()
        || !entry.provider.eq_ignore_ascii_case("Quicker")
        || !path.is_absolute()
        || !path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new("QuickerStarter.exe")))
    {
        return None;
    }
    let id = arg.strip_prefix("quicker:runaction:")?;
    if id.len() != 36 {
        return None;
    }
    uuid::Uuid::parse_str(id).ok().filter(|v| !v.is_nil())
}

pub(crate) fn product_clip(action: &ActionSpec) -> bool {
    matches!(action, ActionSpec::Invoke(call)
            if call.package_id == "examples.n10-rust" && call.action_id == "toggle"
                && call.action_version == 1 && call.input.is_object()
                && call.input.get("profile").is_none_or(|p| p == "product"))
}

pub(crate) fn recognize(slot: &WheelSlot) -> Option<Verb> {
    match slot.label.as_str() {
        "文件菜单" if legacy_id(&slot.action).is_some() => Some(Verb::FileMenu),
        "剪贴板" if product_clip(&slot.action) => Some(Verb::ClipToggle),
        _ => None,
    }
}
