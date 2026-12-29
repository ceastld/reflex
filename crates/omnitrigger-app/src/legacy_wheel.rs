//! 首页、轮盘编辑器与运行提示共用旧入口识别。这里只提供替换建议，不改变执行路径。
use crate::{eaclip::Verb, external_action::ExternalAction, wheels::WheelSlot, ActionSpec};

/// 只识别配置中声明的启动器。显示来源和统计依赖时，带参数和已停用的入口也算。
pub(crate) fn quicker_launcher(entry: &ExternalAction) -> bool {
    entry.provider.trim().eq_ignore_ascii_case("Quicker") && starter_path(&entry.command.program)
}

fn starter_path(program: &str) -> bool {
    let path = std::path::Path::new(program);
    path.is_absolute()
        && path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case(std::ffi::OsStr::new("QuickerStarter.exe"))
        })
}

/// 普通程序命令没有来源声明，要求启动器路径和唯一的动作参数都匹配。
/// 仅用于识别来源，不把手填命令纳入轮盘批量替换。
pub(crate) fn calls_quicker(action: &ActionSpec) -> bool {
    match action {
        ActionSpec::External(entry) => quicker_launcher(entry),
        ActionSpec::Command(command) => {
            starter_path(&command.program) && run_action_id(&command.args).is_some()
        }
        _ => false,
    }
}

/// 轮盘和面板只展示已知类别，不拼接自由填写的来源、可执行文件路径或参数。
pub(crate) fn source_label(action: &ActionSpec) -> Option<&'static str> {
    if calls_quicker(action) {
        return Some("Quicker");
    }
    match action {
        ActionSpec::External(_) => Some("外部动作"),
        ActionSpec::Invoke(_) if product_clip(action) => Some("旧动作包"),
        ActionSpec::Invoke(_) => Some("动作包"),
        _ => None,
    }
}

pub(crate) fn legacy_id(action: &ActionSpec) -> Option<uuid::Uuid> {
    let ActionSpec::External(entry) = action else {
        return None;
    };
    if entry.disabled_reason.is_some()
        || entry.command.working_directory.is_some()
        || entry.provider != entry.provider.trim()
        || !quicker_launcher(entry)
    {
        return None;
    }
    run_action_id(&entry.command.args)
}

fn run_action_id(args: &[String]) -> Option<uuid::Uuid> {
    let [arg] = args else {
        return None;
    };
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

/// 来源展示可以识别带参数的启动器，建议更换则只接受名称和调用格式都匹配的旧格。
pub(crate) fn quicker_history(slot: &WheelSlot) -> Option<Verb> {
    let verb = match slot.label.as_str() {
        "文件菜单" => Verb::FileMenu,
        "剪贴板" => Verb::ClipToggle,
        _ => return None,
    };
    legacy_id(&slot.action).map(|_| verb)
}

pub(crate) fn recognize(slot: &WheelSlot) -> Option<Verb> {
    if slot.label == "剪贴板" && product_clip(&slot.action) {
        Some(Verb::ClipToggle)
    } else {
        quicker_history(slot)
    }
}
