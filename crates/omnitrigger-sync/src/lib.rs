//! 桌面端和同步服务共用的数据契约。基础设置与手势分别校验、修订和合并。
use omnitrigger_core::{Button, Engine, GestureShape, MouseButton, TriggerSpec, WheelDirection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use uuid::Uuid;

pub mod wheels;

pub const MAX_BODY_BYTES: usize = 1024 * 1024;
pub const MAX_TRIGGERS: usize = 512;
pub const MAX_EXCLUSIONS: usize = 256;
pub const MAX_MESSAGE_BYTES: usize = 1024;
pub const PAIR_SECONDS: u64 = 600;
pub const ALINKO_ENDPOINT: &str = "https://account.alinko.cc/omnitrigger/";

/// 设备与服务端各自计算，浏览器地址里没有配对码。
pub fn pairing_pin(token_hash: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(token_hash.as_bytes());
    let number = u32::from_be_bytes(hash[..4].try_into().unwrap());
    format!("{:06}", number % 1_000_000)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest {
    pub token_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairTicket {
    pub code: Uuid,
}

/// 同机登录只登记本机临时端口。回调主机和路径由服务端固定。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopLogin {
    pub token_hash: String,
    pub port: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopTicket {
    pub pair: Uuid,
    pub launch: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopGrant {
    pub pair: Uuid,
    pub code: String,
}

pub fn desktop_callback_path(pair: Uuid) -> String {
    format!("/omnitrigger/login/{pair}")
}

pub fn valid_login_code(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub revision: u64,
    pub data: WorkspaceData,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub base_revision: u64,
    pub data: WorkspaceData,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceData {
    /// 空值表示账号尚未保存这项设置。
    pub theme: Option<Theme>,
    pub excluded_applications: Option<Vec<String>>,
    pub triggers: BTreeMap<Uuid, Trigger>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub held: Vec<InputButton>,
    pub activation: Activation,
    pub message: String,
    pub enabled: bool,
    pub action: BuiltInAction,
}

impl Trigger {
    pub fn spec(&self, id: u64) -> TriggerSpec {
        TriggerSpec {
            id,
            held: self.held.iter().copied().map(Into::into).collect(),
            activation: self.activation.into(),
            pointer_scope: Default::default(),
            process_scope: Default::default(),
            keyboard: Default::default(),
            wheel: Default::default(),
            conditions: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum InputButton {
    Key(u16),
    Left,
    Right,
    Middle,
    X1,
    X2,
}

impl From<Button> for InputButton {
    fn from(button: Button) -> Self {
        match button {
            Button::Key(code) => Self::Key(code),
            Button::Mouse(MouseButton::Left) => Self::Left,
            Button::Mouse(MouseButton::Right) => Self::Right,
            Button::Mouse(MouseButton::Middle) => Self::Middle,
            Button::Mouse(MouseButton::X1) => Self::X1,
            Button::Mouse(MouseButton::X2) => Self::X2,
        }
    }
}

impl From<InputButton> for Button {
    fn from(button: InputButton) -> Self {
        match button {
            InputButton::Key(code) => Self::Key(code),
            InputButton::Left => Self::Mouse(MouseButton::Left),
            InputButton::Right => Self::Mouse(MouseButton::Right),
            InputButton::Middle => Self::Mouse(MouseButton::Middle),
            InputButton::X1 => Self::Mouse(MouseButton::X1),
            InputButton::X2 => Self::Mouse(MouseButton::X2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Activation {
    Press(InputButton),
    Hold {
        button: InputButton,
        duration_ms: u32,
    },
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Gesture {
        button: InputButton,
        #[serde(with = "gesture_shape")]
        shape: GestureShape,
    },
}

mod gesture_shape {
    use omnitrigger_core::{GestureShape, GESTURE_SHAPE_POINTS};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        shape: &GestureShape,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        shape.points().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<GestureShape, D::Error> {
        let points = <[(i16, i16); GESTURE_SHAPE_POINTS]>::deserialize(deserializer)?;
        checked(&points).map_err(serde::de::Error::custom)
    }

    // 跨设备传输的是已保存的模板。拒绝依赖导入端重新采样、平移或缩放的轨迹。
    pub(super) fn checked(
        points: &[(i16, i16); GESTURE_SHAPE_POINTS],
    ) -> Result<GestureShape, &'static str> {
        let raw = points.map(|(x, y)| (i32::from(x), i32::from(y)));
        let shape = GestureShape::from_points(&raw).map_err(|_| "手势轨迹无效。")?;
        if shape.points() != points {
            return Err("手势轨迹未按标准坐标保存。");
        }
        Ok(shape)
    }
}

impl From<Activation> for omnitrigger_core::Activation {
    fn from(activation: Activation) -> Self {
        match activation {
            Activation::Press(button) => Self::Press(button.into()),
            Activation::Hold {
                button,
                duration_ms,
            } => Self::Hold {
                button: button.into(),
                duration_ms,
            },
            Activation::WheelUp => Self::Wheel(WheelDirection::Up),
            Activation::WheelDown => Self::Wheel(WheelDirection::Down),
            Activation::WheelLeft => Self::Wheel(WheelDirection::Left),
            Activation::WheelRight => Self::Wheel(WheelDirection::Right),
            Activation::Gesture { button, shape } => Self::Gesture {
                button: button.into(),
                shape,
            },
        }
    }
}

impl TryFrom<omnitrigger_core::Activation> for Activation {
    type Error = ();

    fn try_from(activation: omnitrigger_core::Activation) -> Result<Self, Self::Error> {
        use omnitrigger_core::Activation as Input;
        Ok(match activation {
            Input::Press(button) => Self::Press(button.into()),
            Input::Hold {
                button,
                duration_ms,
            } => Self::Hold {
                button: button.into(),
                duration_ms,
            },
            Input::Wheel(WheelDirection::Up) => Self::WheelUp,
            Input::Wheel(WheelDirection::Down) => Self::WheelDown,
            Input::Wheel(WheelDirection::Left) => Self::WheelLeft,
            Input::Wheel(WheelDirection::Right) => Self::WheelRight,
            Input::Gesture { button, shape } => Self::Gesture {
                button: button.into(),
                shape,
            },
            Input::Drag { .. } => return Err(()),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInAction {
    Notification,
    ShowPanel,
    ShowSearch,
    Copy,
    Paste,
    Backspace,
    ClipToggle,
    ClipShow,
    FileMenu,
    ClipboardMenu,
    WindowMenu,
    TextMenu,
    SearchToggle,
    SearchClipboard,
}

impl WorkspaceData {
    /// 保持原有工作区的字段和动作范围，避免旧设备接收到无法识别的绑定。
    pub fn validate(&self) -> Result<(), &'static str> {
        Collection::Basic.validate(self)
    }
}

/// 集合由请求的接口决定，不能通过修改上传内容来切换。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collection {
    Basic,
    Gestures,
}

impl Collection {
    pub fn validate(self, data: &WorkspaceData) -> Result<(), &'static str> {
        if self == Self::Gestures && (data.theme.is_some() || data.excluded_applications.is_some())
        {
            return Err("手势集合不能包含主题或全局黑名单。");
        }
        if let Some(names) = &data.excluded_applications {
            if names.len() > MAX_EXCLUSIONS
                || names.iter().any(|name| name.is_empty() || name.len() > 256)
                || omnitrigger_core::ExcludedApplications::new(names.clone()).is_err()
            {
                return Err("全局黑名单包含无效的进程名或条目过多。");
            }
        }
        if data.triggers.len() > MAX_TRIGGERS || data.triggers.keys().any(Uuid::is_nil) {
            return Err("触发器编号无效或条目过多。");
        }
        for trigger in data.triggers.values() {
            let gesture = matches!(trigger.activation, Activation::Gesture { .. });
            if gesture != (self == Self::Gestures) {
                return Err("触发器类型与同步集合不符。");
            }
            if self == Self::Basic
                && !matches!(
                    trigger.action,
                    BuiltInAction::Notification
                        | BuiltInAction::ShowPanel
                        | BuiltInAction::ShowSearch
                )
            {
                return Err("基础触发器不支持此动作。");
            }
            if trigger.held.len() > 16
                || (gesture && trigger.message.trim().is_empty())
                || trigger.message.len() > MAX_MESSAGE_BYTES
                || trigger.message.contains('\0')
            {
                return Err("触发器内容超出同步范围。");
            }
        }
        let specs = data
            .triggers
            .values()
            .enumerate()
            .map(|(index, trigger)| trigger.spec(index as u64 + 1))
            .collect();
        Engine::new(specs).map_err(|_| "同步触发器有无效的组合或彼此冲突。")?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Theme,
    ExcludedApplications,
    Trigger(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Local,
    Remote,
}

#[derive(Debug)]
pub struct Merge {
    pub data: WorkspaceData,
    pub conflicts: Vec<Conflict>,
}

/// 从本机和服务端的共同版本出发，各字段、各触发器独立合并。
/// 有冲突且未选择处理方式时，调用方只可展示差异。
pub fn reconcile(
    base: &WorkspaceData,
    local: &WorkspaceData,
    remote: &WorkspaceData,
    choice: Option<ConflictChoice>,
) -> Merge {
    let mut conflicts = Vec::new();
    let mut conflict = |item| {
        conflicts.push(item);
        choice == Some(ConflictChoice::Remote)
    };
    let theme = merge_value(&base.theme, &local.theme, &remote.theme, || {
        conflict(Conflict::Theme)
    });
    let excluded_applications = merge_value(
        &base.excluded_applications,
        &local.excluded_applications,
        &remote.excluded_applications,
        || conflict(Conflict::ExcludedApplications),
    );
    let ids: BTreeSet<_> = base
        .triggers
        .keys()
        .chain(local.triggers.keys())
        .chain(remote.triggers.keys())
        .copied()
        .collect();
    let triggers = ids
        .into_iter()
        .filter_map(|id| {
            let trigger = merge_value(
                &base.triggers.get(&id),
                &local.triggers.get(&id),
                &remote.triggers.get(&id),
                || conflict(Conflict::Trigger(id)),
            )?;
            Some((id, trigger.clone()))
        })
        .collect();
    Merge {
        data: WorkspaceData {
            theme,
            excluded_applications,
            triggers,
        },
        conflicts,
    }
}

fn merge_value<T: Clone + Eq>(
    base: &T,
    local: &T,
    remote: &T,
    choose_remote: impl FnOnce() -> bool,
) -> T {
    if local == base {
        remote.clone()
    } else if remote == base || local == remote || !choose_remote() {
        local.clone()
    } else {
        remote.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(message: &str) -> Trigger {
        Trigger {
            held: vec![InputButton::Key(20)],
            activation: Activation::Press(InputButton::Key(32)),
            message: message.into(),
            enabled: true,
            action: BuiltInAction::Notification,
        }
    }

    fn gesture() -> Trigger {
        Trigger {
            held: vec![],
            activation: Activation::Gesture {
                button: InputButton::Middle,
                shape: GestureShape::from_polyline(&[(29, 8), (0, 15), (0, 32), (33, 45)]).unwrap(),
            },
            message: "复制".into(),
            enabled: true,
            action: BuiltInAction::Copy,
        }
    }

    #[test]
    fn gesture_shape_keeps_direction_and_rejects_noncanonical_points() {
        let activation = gesture().activation;
        let native = omnitrigger_core::Activation::from(activation);
        assert_eq!(Activation::try_from(native), Ok(activation));
        let omnitrigger_core::Activation::Gesture {
            button: Button::Mouse(MouseButton::Middle),
            shape,
        } = native
        else {
            panic!("手势类型或按键发生变化");
        };
        for expected in [shape, shape.reversed()] {
            assert_eq!(gesture_shape::checked(expected.points()), Ok(expected));
        }
        for invalid in [
            shape.points().map(|_| (0, 0)),
            shape.points().map(|(x, y)| (x / 2, y / 2)),
            shape.points().map(|(x, y)| (x + 1, y)),
            shape.points().map(|(x, y)| (x * 2, y * 2)),
        ] {
            assert!(gesture_shape::checked(&invalid).is_err());
        }
    }

    #[test]
    fn collections_reject_cross_writes_and_allow_empty_gesture_deletion() {
        let id = Uuid::from_u128(1);
        let mut data = WorkspaceData::default();
        assert_eq!(Collection::Gestures.validate(&data), Ok(()));
        data.triggers.insert(id, notice("原有触发器"));
        assert_eq!(data.validate(), Ok(()));
        assert!(Collection::Gestures.validate(&data).is_err());
        for action in [
            BuiltInAction::Copy,
            BuiltInAction::Paste,
            BuiltInAction::Backspace,
            BuiltInAction::ClipToggle,
            BuiltInAction::ClipShow,
            BuiltInAction::FileMenu,
            BuiltInAction::ClipboardMenu,
            BuiltInAction::WindowMenu,
            BuiltInAction::TextMenu,
            BuiltInAction::SearchToggle,
            BuiltInAction::SearchClipboard,
        ] {
            data.triggers.insert(
                id,
                Trigger {
                    action,
                    ..notice("")
                },
            );
            assert!(data.validate().is_err());
            data.triggers.insert(
                id,
                Trigger {
                    action,
                    ..gesture()
                },
            );
            assert_eq!(Collection::Gestures.validate(&data), Ok(()));
        }
        data.triggers.get_mut(&id).unwrap().action = BuiltInAction::Notification;
        assert!(data.validate().is_err());
        assert_eq!(Collection::Gestures.validate(&data), Ok(()));
        data.triggers.get_mut(&id).unwrap().message = "  ".into();
        assert!(Collection::Gestures.validate(&data).is_err());
        data.triggers.get_mut(&id).unwrap().message = "复制".into();
        data.theme = Some(Theme::System);
        assert!(Collection::Gestures.validate(&data).is_err());
        data.theme = None;
        data.excluded_applications = Some(vec![]);
        assert!(Collection::Gestures.validate(&data).is_err());
    }

    #[test]
    fn gesture_registration_rejects_non_mouse_input_and_duplicate_templates() {
        let id = Uuid::from_u128(1);
        let mut data = WorkspaceData {
            triggers: BTreeMap::from([(id, gesture()), (Uuid::from_u128(2), gesture())]),
            ..WorkspaceData::default()
        };
        assert!(Collection::Gestures.validate(&data).is_err());
        data.triggers.remove(&id);
        assert_eq!(Collection::Gestures.validate(&data), Ok(()));
        let trigger = data.triggers.values_mut().next().unwrap();
        if let Activation::Gesture { button, .. } = &mut trigger.activation {
            *button = InputButton::Key(65);
        }
        assert!(Collection::Gestures.validate(&data).is_err());
    }

    #[test]
    fn merges_independent_changes_and_preserves_delete_edit_conflict() {
        let id = Uuid::from_u128(7);
        let base = WorkspaceData {
            theme: Some(Theme::System),
            excluded_applications: Some(vec!["editor.exe".into()]),
            triggers: BTreeMap::from([(id, notice("原始"))]),
        };
        let local = WorkspaceData {
            theme: Some(Theme::Light),
            triggers: BTreeMap::new(),
            ..base.clone()
        };
        let remote = WorkspaceData {
            excluded_applications: Some(vec![]),
            triggers: BTreeMap::from([(id, notice("云端已编辑"))]),
            ..base.clone()
        };
        let preview = reconcile(&base, &local, &remote, None);
        assert_eq!(preview.conflicts, [Conflict::Trigger(id)]);
        let merged = reconcile(&base, &local, &remote, Some(ConflictChoice::Remote)).data;
        assert_eq!(merged.theme, Some(Theme::Light));
        assert_eq!(merged.excluded_applications, Some(vec![]));
        assert_eq!(merged.triggers, remote.triggers);
        assert!(
            reconcile(&base, &local, &remote, Some(ConflictChoice::Local))
                .data
                .triggers
                .is_empty()
        );
    }
}
