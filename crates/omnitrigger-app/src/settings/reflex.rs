//! 合并操作草稿。命令行和主页使用同一个解码器、冲突检查及版本保护。
use super::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::Read};
#[cfg(test)]
mod eaclip_tests;
pub(crate) mod wheel_routes;

const MAX_BYTES: u64 = 512 * 1024;
const STALE: &str = "配置已变化，请刷新后重新生成方案。";
pub(crate) const GUIDE: &str = include_str!("../../../../skills/reflex/references/contract.md");

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub title: String,
    #[serde(default)]
    pub base: Option<String>,
    pub changes: Vec<Value>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Record {
    request: Request,
    #[serde(default)]
    remove: Vec<u64>,
}

#[derive(Debug)]
pub(crate) struct Preview {
    pub title: String,
    pub next: Vec<Binding>,
    pub ids: Vec<u64>,
    pub undo: bool,
    pub routes: Option<std::rc::Rc<crate::reflex_home::routes::Change>>,
    record: Record,
    before: Vec<Binding>,
}

pub(super) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn initial_document() -> Result<String, String> {
    let initial = Settings {
        version: CONFIG_VERSION,
        app_sets: AppSets::new(),
        scenes: SceneDefinitions::new(),
        excluded_applications: Vec::new(),
        bindings: defaults().iter().map(Into::into).collect(),
    };
    serde_json::to_string(&initial).map_err(|e| e.to_string())
}

fn snapshot(path: &Path) -> Result<(Snapshot, String), String> {
    crate::script_runtime::check_local_path(path)?;
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => initial_document()?,
        Err(e) => return Err(e.to_string()),
    };
    Ok((decode_with_definitions(&text)?, hash(text.as_bytes())))
}

pub(crate) fn for_edit(
    path: &Path,
    id: u64,
    live: &[Binding],
) -> Result<(Binding, String), String> {
    let (data, base) = snapshot(path)?;
    if !same_bindings(live, &data.configuration.bindings) {
        return Err(STALE.into());
    }
    let item = live.iter().find(|item| item.spec.id == id).ok_or(STALE)?;
    Ok((item.clone(), base))
}

fn path_for(config: &Path, undo: bool) -> Result<PathBuf, String> {
    let mut name = config.file_name().ok_or("配置路径无效")?.to_os_string();
    name.push(if undo {
        ".reflex-undo"
    } else {
        ".reflex-review"
    });
    let path = config.with_file_name(name);
    crate::script_runtime::check_local_path(&path)?;
    Ok(path)
}

fn bytes(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    check_size(buf, "方案")
}

fn check_size(buf: Vec<u8>, kind: &str) -> Result<Vec<u8>, String> {
    if buf.len() as u64 > MAX_BYTES {
        return Err(format!("{kind}不能超过 512 KiB。"));
    }
    Ok(buf)
}

fn read_record(path: &Path) -> Result<Option<Record>, String> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    crate::local_files::parse_config_json_bytes(&bytes(file)?)
        .map(Some)
        .map_err(|e| format!("读取方案失败：{e}"))
}

fn encode(record: &Record, kind: &str) -> Result<Vec<u8>, String> {
    let raw = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    check_size(raw, kind)
}

pub(crate) fn binding_value(binding: &Binding) -> Value {
    json!(BindingDto::from(binding))
}

pub(crate) fn labels(binding: &Binding) -> Vec<String> {
    use crate::Icon;
    crate::caps_for(&binding.spec)
        .into_iter()
        .map(|cap| {
            let direction = match cap.arrow {
                Some(Icon::ArrowUp) => "↑",
                Some(Icon::ArrowDown) => "↓",
                Some(Icon::ArrowLeft) => "←",
                Some(Icon::ArrowRight) => "→",
                _ => "",
            };
            format!("{}{direction}", cap.label)
        })
        .collect()
}

pub(crate) fn summary(binding: &Binding) -> Value {
    let caps = labels(binding);
    json!({"id":binding.spec.id, "name":binding.message, "enabled":binding.enabled,
        "trigger":caps, "scope":crate::binding_context_label(binding), "effect":crate::action_detail(&binding.action)})
}

#[derive(Debug, Serialize)]
pub(crate) struct Rejection {
    status: &'static str,
    code: &'static str,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<[u64; 2]>,
}

impl From<String> for Rejection {
    fn from(reason: String) -> Self {
        Self {
            status: "rejected",
            code: "invalid_request",
            reason,
            conflict: None,
        }
    }
}

impl From<&str> for Rejection {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

impl From<RegistrationError> for Rejection {
    fn from(error: RegistrationError) -> Self {
        use RegistrationError::*;
        let reason = error.to_string();
        let pair = match error {
            ConflictingModifierDelivery { first, second }
            | CapturedPriorityConflict { first, second }
            | ConflictingPrefixPolicy { first, second, .. }
            | DuplicateTrigger { first, second } => [first, second],
            TerminalIsPrefix {
                terminal_binding,
                prefix_binding,
            } => [terminal_binding, prefix_binding],
            GestureDragConflict {
                gesture_binding,
                drag_binding,
            } => [gesture_binding, drag_binding],
            TimingConflict {
                hold_binding,
                drag_binding,
                ..
            } => [hold_binding, drag_binding],
            _ => return reason.into(),
        };
        Self {
            status: "rejected",
            code: "trigger_conflict",
            reason: format!("{}（#{} 与 #{}）", reason, pair[0], pair[1]),
            conflict: Some(pair),
        }
    }
}

fn prepare(config: &Path, mut record: Record, undo: bool) -> Result<Preview, Rejection> {
    let request = &mut record.request;
    let count = request.changes.len() + record.remove.len();
    if !(1..=32).contains(&count) || (!undo && !record.remove.is_empty()) {
        return Err("一次方案需要 1 至 32 项操作，不支持直接删除。".into());
    }
    if request.title.trim().is_empty()
        || request.title.chars().count() > 80
        || request.title.chars().any(char::is_control)
    {
        return Err("请填写 1 至 80 字的单行方案名称。".into());
    }
    if request.has_routes() {
        if undo || !record.remove.is_empty() {
            return Err("轮盘直连只能通过轮盘撤销记录恢复。".into());
        }
        return wheel_routes::prepare_routes(config, record).map_err(Into::into);
    }
    let (snapshot, base) = snapshot(config)?;
    let before = snapshot.configuration.bindings;
    let mut next = before.clone();
    if request.base.as_ref().is_some_and(|v| v != &base) {
        return Err(STALE.into());
    }
    let mut ids = Vec::new();
    let mut highest = before.iter().map(|b| b.spec.id).max().unwrap_or(0);
    for raw in &request.changes {
        let mut raw = raw.clone();
        let object = raw.as_object_mut().ok_or("每个操作必须是对象。")?;
        let replace = object.contains_key("id");
        if replace && request.base.is_none() {
            return Err("修改已有操作需要 get 返回的 base。".into());
        }
        if !replace {
            highest = highest.checked_add(1).ok_or("没有可用的操作编号。")?;
            object.insert("id".into(), json!(highest));
        }
        if !object.contains_key("action")
            || object.contains_key("command")
            || object.contains_key("show_panel")
            || object["action"].is_null()
        {
            return Err("请在 action 中明确指定操作。".into());
        }
        let dto: BindingDto =
            serde_json::from_value(raw).map_err(|e| format!("操作格式有误：{e}"))?;
        let binding = dto.into_binding(
            CONFIG_VERSION,
            &snapshot.definitions.app_sets,
            &snapshot.configuration.scenes,
        )?;
        let id = binding.spec.id;
        if ids.contains(&id) {
            return Err(format!("方案内重复修改了 #{id}。").into());
        }
        ids.push(id);
        if replace {
            let previous = next
                .iter_mut()
                .find(|b| b.spec.id == id)
                .ok_or_else(|| format!("没有操作 #{id}。"))?;
            *previous = binding;
        } else {
            next.push(binding);
        }
    }
    for &id in &record.remove {
        if ids.contains(&id) || !before.iter().any(|b| b.spec.id == id) {
            return Err(STALE.into());
        }
        next.retain(|b| b.spec.id != id);
        ids.push(id);
    }
    if same_bindings(&before, &next) {
        return Err("没有需要保存的更改。".into());
    }
    validate_registration(&next)?;
    validate_actions(&next)?;
    request.base = Some(base);
    Ok(Preview {
        title: request.title.clone(),
        next,
        ids,
        before,
        record,
        undo,
        routes: None,
    })
}

#[cfg(test)]
pub(crate) fn stage(config: &Path, request: Request, save: bool) -> Result<Preview, Rejection> {
    stage_cli(config, request, save, false)
}

fn stage_cli(
    config: &Path,
    request: Request,
    save: bool,
    test_data: bool,
) -> Result<Preview, Rejection> {
    stage_cli_with(config, request, save, test_data, || {
        crate::plugins::Plugins::for_eaclip_check(config, test_data)
    })
}

fn stage_cli_with(
    config: &Path,
    request: Request,
    save: bool,
    test_data: bool,
    mut load_plugins: impl FnMut() -> Result<crate::plugins::Plugins, crate::plugins::PluginError>,
) -> Result<Preview, Rejection> {
    use crate::action_packages::{self, ClipboardRoute};
    // 与 --check-action 使用相同的调用检查，纯内置方案无需打开动作目录。
    let mut service = None;
    let mut plugins = None;
    let mut connector_checked = false;
    stage_with_dependencies(
        config,
        request,
        save,
        |call| {
            let service = service.get_or_insert_with(|| action_packages::service(config));
            action_packages::clipboard_route(test_data, call, service.catalog())
                .and_then(|route| match route {
                    ClipboardRoute::WorkspaceHistory => Ok(()),
                    ClipboardRoute::Package => service.check_availability(call),
                })
                .err()
                .map(|e| e.to_string())
        },
        |reference| {
            let plugins = plugins
                .get_or_insert_with(&mut load_plugins)
                .as_ref()
                .map_err(ToString::to_string)?;
            let verb = plugins
                .eaclip_verb(reference, test_data)
                .map_err(|e| e.to_string())?;
            if verb.needs_page_connector() && !connector_checked {
                check_browser_connector(config)?;
                connector_checked = true;
            }
            Ok(())
        },
        |change| wheel_routes::check_dependencies(config, test_data, change),
    )
}

fn check_browser_connector(config: &Path) -> Result<(), String> {
    let status = crate::browser_connector::load(config).map_err(|e| e.to_string())?;
    if !(status.enabled && status.registered && status.installed) {
        return Err("请先在扩展页安装浏览器连接器。".into());
    }
    Ok(())
}

pub(crate) fn stage_checked(
    config: &Path,
    request: Request,
    save: bool,
    unavailable: impl FnMut(&omnitrigger_actions::ActionCall) -> Option<String>,
) -> Result<Preview, Rejection> {
    stage_with_dependencies(config, request, save, unavailable, |_| Ok(()), |_| Ok(()))
}

fn stage_with_dependencies(
    config: &Path,
    request: Request,
    save: bool,
    mut unavailable: impl FnMut(&omnitrigger_actions::ActionCall) -> Option<String>,
    mut check_eaclip: impl FnMut(&PluginActionRef) -> Result<(), String>,
    check_routes: impl FnOnce(&crate::reflex_home::routes::Change) -> Result<(), String>,
) -> Result<Preview, Rejection> {
    let preview = prepare(
        config,
        Record {
            request,
            remove: vec![],
        },
        false,
    )?;
    // 补入 base 后的方案与原绑定生成的撤销记录各自受限，检查和提交共用预检。
    let data = encode(&preview.record, "待确认方案")?;
    if let Some(change) = &preview.routes {
        check_routes(change)?;
    } else {
        encode(&preview.inverse(), "撤销记录")?;
    }
    for &id in &preview.ids {
        let Some(binding) = preview.after(id).filter(|b| b.enabled) else {
            continue;
        };
        let reason = match &binding.action {
            ActionSpec::Invoke(call) => {
                unavailable(call).map(|reason| format!("操作 #{id} 的动作包不可用。{reason}"))
            }
            ActionSpec::Plugin(reference) if reference.plugin_id == crate::eaclip::ID => {
                check_eaclip(reference)
                    .err()
                    .map(|reason| format!("操作 #{id} 的 EaClip 动作不可用。{reason}"))
            }
            _ => None,
        };
        if let Some(reason) = reason {
            return Err(Rejection {
                status: "rejected",
                code: "action_unavailable",
                reason,
                conflict: None,
            });
        }
    }
    if save {
        let path = path_for(config, false)?;
        let _lock = lock_config(&path, "定制方案")?;
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("已有待确认方案，请先在首页确认或放弃。".into());
        }
        atomic_create_new(&path, &data)?;
    }
    Ok(preview)
}

/// 入口只核对待确认文件是否存在，详情与版本检查仍由首页处理。
pub(crate) fn has_pending(config: &Path) -> Result<bool, String> {
    path_for(config, false)?
        .try_exists()
        .map_err(|e| e.to_string())
}

/// 仅更新原文中的开关，保留手势方向简写、场景和集合引用。调用方持有热键和轮盘锁。
pub(crate) fn save_enabled_locked(
    config: &Path,
    _bindings_lock: &fs::File,
    previous: &[Binding],
    next: &[Binding],
) -> Result<(), String> {
    let (source, existed) = match fs::read_to_string(config) {
        Ok(text) => (text, true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (initial_document()?, false),
        Err(error) => return Err(error.to_string()),
    };
    if !same_bindings(&decode(&source)?, previous) {
        return Err(STALE.into());
    }
    let mut document = parse(&source)?;
    upgrade_binding_document(&mut document, previous)?;
    for (item, binding) in document.bindings.iter_mut().zip(next) {
        item.enabled = binding.enabled;
    }
    let text = serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?;
    if !same_bindings(&decode(&text)?, next) {
        return Err(STALE.into());
    }
    save_binding_document(config, existed.then_some(&source), text.as_bytes())
}

#[test]
fn pending_marker_does_not_parse_the_request_or_confuse_it_with_undo() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("bindings.json");
    fs::write(path_for(&config, true).unwrap(), b"{}").unwrap();
    assert!(!has_pending(&config).unwrap());
    fs::write(path_for(&config, false).unwrap(), b"invalid").unwrap();
    assert!(has_pending(&config).unwrap());
    assert!(pending(&config, false).is_err());
    assert!(has_pending(Path::new("")).is_err());
}

pub(crate) fn pending(config: &Path, undo: bool) -> Result<Option<Preview>, String> {
    read_record(&path_for(config, undo)?)?
        .map(|record| {
            if record.request.base.is_none() {
                return Err(STALE.into());
            }
            prepare(config, record, undo).map_err(|e| e.reason)
        })
        .transpose()
}

pub(crate) fn has_undo(config: &Path) -> bool {
    path_for(config, true)
        .and_then(|p| read_record(&p))
        .is_ok_and(|record| {
            record.and_then(|r| r.request.base).is_some_and(|base| {
                crate::script_runtime::check_local_path(config).is_ok()
                    && fs::read(config).is_ok_and(|bytes| hash(&bytes) == base)
            })
        })
}

pub(crate) fn discard(config: &Path, seen: Option<&Preview>) -> Result<(), String> {
    let path = path_for(config, false)?;
    let _lock = lock_config(&path, "定制方案")?;
    if let Some(preview) = seen {
        if read_record(&path)?.as_ref() != Some(&preview.record) {
            return Err(STALE.into());
        }
    } else if pending(config, false).is_ok() {
        return Err(STALE.into());
    }
    fs::remove_file(path).map_err(|e| e.to_string())
}

impl Preview {
    pub(crate) fn verify(&self, live: &[Binding]) -> Result<(), String> {
        if !same_bindings(&self.before, live) {
            return Err("窗口与磁盘配置不同，请重新加载触发器。".into());
        }
        Ok(())
    }

    pub(crate) fn after(&self, id: u64) -> Option<&Binding> {
        self.next.iter().find(|b| b.spec.id == id)
    }

    fn inverse(&self) -> Record {
        let mut changes = Vec::new();
        let mut remove = Vec::new();
        for &id in &self.ids {
            match self.before.iter().find(|b| b.spec.id == id) {
                Some(old) => changes.push(binding_value(old)),
                None => remove.push(id),
            }
        }
        Record {
            request: Request {
                title: self.title.clone(),
                base: Some("0".repeat(64)),
                changes,
            },
            remove,
        }
    }

    // 复用保存锁与原子替换。成功之后的辅助文件清理失败不能伪装为保存失败。
    pub(crate) fn commit(&self, config: &Path, live: &[Binding]) -> Result<Option<String>, String> {
        if self.routes.is_some() {
            return Err("轮盘方案不能保存为触发器。".into());
        }
        self.verify(live)?;
        let draft = path_for(config, false)?;
        let _lock = lock_config(&draft, "定制方案")?;
        let checkpoint = path_for(config, true)?;
        let active = if self.undo { &checkpoint } else { &draft };
        if read_record(active)?.as_ref() != Some(&self.record) || (self.undo && draft.exists()) {
            return Err(STALE.into());
        }
        let mut inverse = self.inverse();
        if !self.undo {
            encode(&inverse, "撤销记录")?;
        }
        let base = self.record.request.base.as_deref().ok_or(STALE)?;
        let result =
            save_projected_configuration_checked(config, live, &self.next, None, Some(base))
                .map_err(|e| e.message())?;
        if !self.undo {
            inverse.request.base = Some(result);
            if let Err(e) =
                encode(&inverse, "撤销记录").and_then(|data| atomic_write(&checkpoint, &data))
            {
                let _ = fs::remove_file(active);
                return Ok(Some(format!("已保存，无法创建撤销记录：{e}")));
            }
        }
        Ok(fs::remove_file(active)
            .err()
            .map(|e| format!("已保存，清理方案失败：{e}")))
    }
}

pub(crate) fn check_base(original: Option<&str>, expected: &str) -> Result<(), TriggerError> {
    let matches = match original {
        Some(text) => hash(text.as_bytes()),
        None => hash(initial_document()?.as_bytes()),
    } == expected;
    if matches {
        Ok(())
    } else {
        Err(TriggerError::ReloadRequired(STALE.into()))
    }
}

pub(crate) fn cli(args: &[String], startup: &crate::profiles::Startup) -> Result<Value, Rejection> {
    let config = path();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["guide"] => {
            Ok(json!({"product":"Reflex","version":env!("CARGO_PKG_VERSION"),"guide":GUIDE}))
        }
        ["wheel-routes", id] => Ok(wheel_routes::list(&config, id)?),
        ["wheel-cleanup", id] => Ok(wheel_routes::cleanup(&config, id)?),
        ["list"] | ["get", _] => {
            let (snapshot, base) = snapshot(&config)?;
            let bindings = snapshot.configuration.bindings;
            if let [_, id] = args.as_slice() {
                let id = id.parse::<u64>().map_err(|_| "需要数字编号。")?;
                let item = bindings
                    .iter()
                    .find(|b| b.spec.id == id)
                    .ok_or("未找到操作。")?;
                Ok(json!({"base":base,"binding":binding_value(item)}))
            } else {
                Ok(
                    json!({"base":base,"items":bindings.iter().map(summary).collect::<Vec<_>>(),
                  "pending":read_record(&path_for(&config,false)?)?.map(|r|r.request.title),"has_undo":has_undo(&config)}),
                )
            }
        }
        [verb @ ("check" | "propose"), file] => {
            let data = if *file == "-" {
                bytes(std::io::stdin().lock())?
            } else {
                crate::script_runtime::check_local_path(Path::new(file))?;
                bytes(fs::File::open(file).map_err(|e| e.to_string())?)?
            };
            let request =
                crate::local_files::parse_config_json_bytes(&data).map_err(|e| e.to_string())?;
            let save = *verb == "propose";
            let preview = stage_cli(&config, request, save, startup.test_data)?;
            let mut notified = false;
            if save
                && config
                    .file_name()
                    .is_some_and(|f| f.eq_ignore_ascii_case("bindings.json"))
            {
                notified = startup
                    .workspace_key(&config)
                    .and_then(|key| {
                        omnitrigger_windows::WorkspaceInstance::open_page(
                            &key,
                            omnitrigger_windows::WorkspacePage::Reflex,
                        )
                    })
                    .is_ok_and(|instance| instance.is_none());
            }
            let items = if preview.routes.is_some() {
                preview.record.request.changes
            } else {
                preview.ids.iter().filter_map(|&id| preview.after(id)).map(summary).collect()
            };
            Ok(
                json!({"status":if save{"pending"}else{"checked"},"title":preview.title,
                "items":items,"base":preview.record.request.base,"notified":notified}),
            )
        }
        _ => Err(
            "用法：--reflex guide | list | get <编号> | wheel-routes <轮盘标识> | wheel-cleanup <轮盘标识> | check <文件或 -> | propose <文件或 ->"
                .into(),
        ),
    }
}
