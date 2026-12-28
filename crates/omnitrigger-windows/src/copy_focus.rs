//! 在动作线程复核将收到复制快捷键的原窗口。这里不注入按键，也不读取剪贴板。
use crate::{ScriptTarget, ScriptTargetSnapshot};
use windows::Win32::{
    Foundation::HWND,
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, IsWindowEnabled},
        WindowsAndMessaging::{
            GetAncestor, GetClassNameW, GetGUIThreadInfo, GetWindowLongPtrW,
            GetWindowThreadProcessId, IsWindowVisible, ES_PASSWORD, GA_ROOT, GUITHREADINFO,
            GWL_STYLE,
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyFocus {
    root: ScriptTargetSnapshot,
    focus: usize,
    thread: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFocusError {
    Changed,
    Protected,
    Busy,
}

fn protected_class(class: &str, password_style: bool) -> bool {
    let name = class.to_ascii_lowercase();
    name.is_empty()
        || matches!(
            name.as_str(),
            "consolewindowclass"
                | "cascadia_hosting_window_class"
                | "pseudoconsolewindow"
                | "mintty"
                | "putty"
                | "virtualconsoleclass"
                | "virtualconsoleclassmain"
                | "tscshellcontainerclass"
                | "shell_traywnd"
                | "shell_secondarytraywnd"
                | "credential dialog xaml host"
        )
        || name.contains("termcontrol")
        || name.contains("xterm")
        || (password_style && (name == "edit" || name.starts_with("richedit")))
}

fn inspect_class(hwnd: HWND) -> Result<(), CopyFocusError> {
    let mut class = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut class) };
    if len <= 0 || len >= class.len() as i32 - 1 {
        return Err(CopyFocusError::Changed);
    }
    let name = String::from_utf16(&class[..len as usize]).map_err(|_| CopyFocusError::Changed)?;
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    if protected_class(&name, style & ES_PASSWORD as isize != 0) {
        return Err(CopyFocusError::Protected);
    }
    Ok(())
}

fn observation(target: &ScriptTarget) -> Result<CopyFocus, CopyFocusError> {
    let changed = |_| CopyFocusError::Changed;
    target.ensure_foreground().map_err(changed)?;
    let root = target.snapshot().map_err(changed)?;
    let hwnd = HWND(root.window_handle as *mut _);
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(root.thread_id, &mut info) }.map_err(|_| CopyFocusError::Changed)?;
    let focus = info.hwndFocus;
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(focus, Some(&mut pid)) };
    if thread == 0
        || pid != root.process_id
        || info.hwndActive != hwnd
        || unsafe { GetAncestor(focus, GA_ROOT) } != hwnd
        || !unsafe { IsWindowVisible(focus) }.as_bool()
        || !unsafe { IsWindowEnabled(focus) }.as_bool()
    {
        return Err(CopyFocusError::Changed);
    }
    if !info.hwndMenuOwner.0.is_null() || !info.hwndMoveSize.0.is_null() {
        return Err(CopyFocusError::Busy);
    }
    inspect_class(hwnd)?;
    if focus != hwnd {
        inspect_class(focus)?;
    }
    target.ensure_foreground().map_err(changed)?;
    Ok(CopyFocus {
        root,
        focus: focus.0 as usize,
        thread,
    })
}

fn interfering_input(down: impl FnMut(u16) -> bool) -> bool {
    crate::shortcut::MODIFIERS
        .into_iter()
        .chain([0x10, 0x11, 0x12, 0x43, 0x01, 0x02, 0x04, 0x05, 0x06])
        .any(down)
}

impl CopyFocus {
    pub fn capture(target: &ScriptTarget) -> Result<Self, CopyFocusError> {
        observation(target)
    }

    /// 只检查可见的按下状态；不把高位未置位当作物理来源或后续输入不变的证明。
    pub fn check(&self, target: &ScriptTarget) -> Result<(), CopyFocusError> {
        if *self != observation(target)? {
            return Err(CopyFocusError::Changed);
        }
        if interfering_input(|vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0) {
            return Err(CopyFocusError::Busy);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_classes_and_password_edits_block_only_the_copy_path() {
        for class in [
            "ConsoleWindowClass",
            "CASCADIA_HOSTING_WINDOW_CLASS",
            "XTerm",
            "PuTTY",
            "PseudoConsoleWindow",
            "TermControl",
            "",
        ] {
            assert!(protected_class(class, false));
        }
        for class in ["Edit", "RICHEDIT50W"] {
            assert!(protected_class(class, true));
            assert!(!protected_class(class, false));
        }
        for class in ["Chrome_WidgetWin_1", "DirectUIHWND", "SysListView32"] {
            assert!(!protected_class(class, true));
        }
    }

    #[test]
    fn held_modifiers_copy_key_or_mouse_buttons_block_chords_without_changing_them() {
        for key in [
            0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0x5b, 0x5c, 0x10, 0x11, 0x12, 0x43, 1, 2, 4, 5, 6,
        ] {
            assert!(interfering_input(|vk| vk == key));
        }
        assert!(!interfering_input(|vk| vk == 0x59));
    }
}
