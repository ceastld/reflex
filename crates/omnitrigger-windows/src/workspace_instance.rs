//! 同一配置窗口共享唤回事件，设置入口在唤回前另行标记目标页。
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{
            GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS,
            HANDLE, WAIT_OBJECT_0,
        },
        System::Threading::{
            CreateEventW, OpenEventW, ResetEvent, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
        },
    },
};

pub struct WorkspaceInstance {
    show: OwnedHandle,
    pages: [(WorkspacePage, OwnedHandle); 5],
    wheels_changed: OwnedHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePage {
    Current,
    Settings,
    AccountSettings,
    WheelEditor,
    BrowserConnector,
    Reflex,
}

fn take_event(event: &OwnedHandle) -> bool {
    unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), 0) == WAIT_OBJECT_0 }
}

fn workspace_event(name: &str) -> Result<(OwnedHandle, bool), String> {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let event = CreateEventW(None, false, false, PCWSTR(name.as_ptr()))
            .map_err(|error| format!("打开配置窗口事件失败：{error}"))?;
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        Ok((OwnedHandle::from_raw_handle(event.0), existing))
    }
}

impl WorkspaceInstance {
    pub fn open(key: &str) -> Result<Option<Self>, String> {
        Self::open_with_settings(key, false)
    }

    pub fn open_with_settings(key: &str, settings_page: bool) -> Result<Option<Self>, String> {
        Self::open_page(
            key,
            if settings_page {
                WorkspacePage::Settings
            } else {
                WorkspacePage::Current
            },
        )
    }

    pub fn open_page(key: &str, page: WorkspacePage) -> Result<Option<Self>, String> {
        Self::acquire(key, Some(page))
    }

    pub fn open_in_tray(key: &str) -> Result<Option<Self>, String> {
        Self::acquire(key, None)
    }

    /// 只通知已运行的同一工作区。初次启动和旧版本直接依赖磁盘上的配置。
    pub fn notify_wheels_changed(key: &str) -> Result<bool, String> {
        let name = format!("Local\\OmniTrigger.Workspace.{key}.WheelsChanged");
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let event = match OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) {
                Ok(handle) => OwnedHandle::from_raw_handle(handle.0),
                Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                    return Ok(false)
                }
                Err(error) => return Err(format!("打开轮盘刷新事件失败：{error}")),
            };
            SetEvent(HANDLE(event.as_raw_handle()))
                .map_err(|error| format!("通知工作区刷新轮盘失败：{error}"))?;
        }
        Ok(true)
    }

    pub fn take_wheels_changed(&self) -> bool {
        take_event(&self.wheels_changed)
    }

    fn acquire(key: &str, request: Option<WorkspacePage>) -> Result<Option<Self>, String> {
        let name = format!("Local\\OmniTrigger.Workspace.{key}");
        // 先打开各页事件。另一个进程一旦看到窗口身份，就能转交请求。
        let (account, supports_account) = workspace_event(&format!("{name}.AccountSettings"))?;
        let (wheels_changed, _) = workspace_event(&format!("{name}.WheelsChanged"))?;
        let pages = [
            (
                WorkspacePage::Reflex,
                workspace_event(&format!("{name}.Reflex"))?.0,
            ),
            (
                WorkspacePage::Settings,
                workspace_event(&format!("{name}.Settings"))?.0,
            ),
            (WorkspacePage::AccountSettings, account),
            (
                WorkspacePage::WheelEditor,
                workspace_event(&format!("{name}.WheelEditor"))?.0,
            ),
            (
                WorkspacePage::BrowserConnector,
                workspace_event(&format!("{name}.BrowserConnector"))?.0,
            ),
        ];
        let (show, existing) = workspace_event(&name)?;
        if !existing {
            return Ok(Some(Self {
                show,
                pages,
                wheels_changed,
            }));
        }
        let Some(page) = request else {
            return Ok(None);
        };
        if page == WorkspacePage::AccountSettings && !supports_account {
            return Err("正在运行的 Reflex 版本不支持直接打开账号设置，请更新或重启。".into());
        }
        unsafe {
            if page != WorkspacePage::Current {
                // 唤回当前页时保留已提交的选页请求。连续指定不同页时采用最后一页。
                for (target, event) in &pages {
                    if *target != page {
                        ResetEvent(HANDLE(event.as_raw_handle()))
                            .map_err(|error| format!("重置窗口页面请求失败：{error}"))?;
                    }
                }
                for (target, event) in &pages {
                    if *target == page {
                        SetEvent(HANDLE(event.as_raw_handle()))
                            .map_err(|error| format!("通知原窗口切换页面失败：{error}"))?;
                    }
                }
            }
            SetEvent(HANDLE(show.as_raw_handle()))
                .map_err(|error| format!("通知原配置窗口失败：{error}"))?;
        }
        Ok(None)
    }

    pub fn take_open_request(&self) -> bool {
        take_event(&self.show)
    }

    pub fn take_settings_request(&self) -> bool {
        self.pages
            .iter()
            .any(|(page, event)| *page == WorkspacePage::Settings && take_event(event))
    }

    pub fn take_page_request(&self) -> Option<WorkspacePage> {
        if !self.take_open_request() {
            return None;
        }
        let mut requested = WorkspacePage::Current;
        for (page, event) in &self.pages {
            if take_event(event) {
                requested = *page;
            }
        }
        Some(requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_pages_coalesce_and_plain_launch_keeps_the_pending_page() {
        use WorkspacePage::*;
        let key = format!("page-routing-{}", std::process::id());
        let owner = WorkspaceInstance::open_page(&key, WheelEditor)
            .unwrap()
            .unwrap();
        assert_eq!(owner.take_page_request(), None);
        for (first, last) in [
            (Settings, AccountSettings),
            (AccountSettings, Settings),
            (Settings, Reflex),
            (Reflex, WheelEditor),
            (Settings, WheelEditor),
            (WheelEditor, BrowserConnector),
            (BrowserConnector, Settings),
        ] {
            for page in [first, last, Current] {
                assert!(WorkspaceInstance::open_page(&key, page).unwrap().is_none());
            }
            assert!(WorkspaceInstance::open_in_tray(&key).unwrap().is_none());
            assert_eq!(owner.take_page_request(), Some(last));
            assert_eq!(owner.take_page_request(), None);
        }
        assert!(WorkspaceInstance::open(&key).unwrap().is_none());
        assert_eq!(owner.take_page_request(), Some(Current));
    }

    #[test]
    fn wheel_refresh_is_scoped_coalesced_and_independent_of_navigation() {
        let key = format!("wheel-{}", std::process::id());
        assert!(!WorkspaceInstance::notify_wheels_changed(&key).unwrap());
        let owner = WorkspaceInstance::open_in_tray(&key).unwrap().unwrap();
        let other = WorkspaceInstance::open(&format!("{key}-other"))
            .unwrap()
            .unwrap();
        for _ in 0..2 {
            assert!(WorkspaceInstance::notify_wheels_changed(&key).unwrap());
        }
        assert_eq!(owner.take_page_request(), None);
        assert!(!other.take_wheels_changed());
        let page = WorkspacePage::AccountSettings;
        assert!(WorkspaceInstance::open_page(&key, page).unwrap().is_none());
        assert!(owner.take_wheels_changed());
        assert!(!owner.take_wheels_changed());
        assert_eq!(owner.take_page_request(), Some(page));
        drop(owner);
        assert!(!WorkspaceInstance::notify_wheels_changed(&key).unwrap());
    }

    #[test]
    fn unsupported_account_page_does_not_show_an_older_workspace() {
        let key = format!("old-workspace-{}", std::process::id());
        let (show, _) = workspace_event(&format!("Local\\OmniTrigger.Workspace.{key}")).unwrap();
        assert!(WorkspaceInstance::open_page(&key, WorkspacePage::AccountSettings).is_err());
        assert!(!WorkspaceInstance::notify_wheels_changed(&key).unwrap());
        assert!(!take_event(&show));
    }

    #[test]
    fn duplicate_launch_wakes_only_its_workspace_and_exit_allows_reopen() {
        let key = format!("test-{}", std::process::id());
        let first = WorkspaceInstance::open(&key).unwrap().unwrap();
        let other = WorkspaceInstance::open(&format!("{key}-other"))
            .unwrap()
            .unwrap();
        assert!(!first.take_open_request());
        assert!(WorkspaceInstance::open_in_tray(&key).unwrap().is_none());
        assert!(!first.take_open_request() && !first.take_settings_request());
        assert!(WorkspaceInstance::open(&key).unwrap().is_none());
        assert!(first.take_open_request());
        assert!(!first.take_open_request());
        assert!(!other.take_open_request());
        assert!(!first.take_settings_request());
        assert!(WorkspaceInstance::open_with_settings(&key, true)
            .unwrap()
            .is_none());
        assert!(WorkspaceInstance::open(&key).unwrap().is_none());
        assert!(first.take_open_request() && first.take_settings_request());
        assert!(!first.take_settings_request());
        assert!(!other.take_open_request() && !other.take_settings_request());
        drop(first);
        assert!(WorkspaceInstance::open(&key).unwrap().is_some());
    }
}
