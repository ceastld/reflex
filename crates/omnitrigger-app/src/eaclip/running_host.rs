//! 运行实例可能与安装清单所指的版本不同。诊断、切页和新建笔记共用同一份核验规则。
use super::{Host, Verb, HISTORY_VERBS, WHEEL_VERBS};
use crate::{
    plugins::{PluginActionRef, Plugins},
    settings::Binding,
    wheels::Wheels,
    ActionSpec,
};
use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};

/// 保持前三个入口的输出顺序。只统计精确的插件引用，不根据格名推断用途。
pub(crate) fn saved_routes(catalog: &Plugins, bindings: &[Binding], wheels: &Wheels) -> Vec<Value> {
    let verbs = std::iter::once(Verb::FileMenu).chain(HISTORY_VERBS).chain(
        WHEEL_VERBS
            .into_iter()
            .filter(|verb| *verb != Verb::FileMenu),
    );
    let mut routes = Vec::new();
    for verb in verbs {
        let reference = PluginActionRef::eaclip(verb);
        let action = ActionSpec::Plugin(reference.clone());
        let active = bindings
            .iter()
            .filter(|item| item.enabled && item.action == action)
            .count();
        let slots = wheels
            .wheels
            .iter()
            .flat_map(|wheel| {
                wheel
                    .slots
                    .iter()
                    .chain(wheel.app_overrides.iter().flat_map(|app| &app.slots))
            })
            .filter(|slot| slot.action == action)
            .count();
        routes.push(json!({
            "action":verb.id(),
            "available": catalog.eaclip_verb(&reference, false).is_ok_and(|resolved| resolved == verb),
            "enabledBindings":active,
            "wheelSlots":slots,
        }));
    }
    routes
}

#[derive(Deserialize)]
struct AppInfo {
    #[serde(rename = "clipHost")]
    host: Build,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Build {
    file_version: String,
    assembly_version: String,
    is_debug_configuration: bool,
    runtime: String,
}

struct VerifiedBuild {
    version: Version,
    runtime: &'static str,
    registered: bool,
}

impl VerifiedBuild {
    fn summary(&self) -> Value {
        let kind = if self.registered {
            "registeredDev"
        } else {
            "installed"
        };
        json!({"kind": kind, "version": self.version.to_string(), "runtime": self.runtime})
    }

    fn supports_draft_protection(&self) -> bool {
        // 0.34.13 起，GPUI 在切页或打开新草稿前检查未保存的收藏和短语。
        self.runtime == "gpui+rust" && self.version >= Version::new(0, 34, 13)
    }
}

pub(super) fn require_draft_protection(host: &Host, verb: Verb) -> Result<(), String> {
    check_draft_protection(verb, || query(host))
}

fn check_draft_protection(
    verb: Verb,
    running: impl FnOnce() -> Option<VerifiedBuild>,
) -> Result<(), String> {
    // 从其他窗口再次触发新建时，原草稿仍可能在后台编辑。
    let message = match verb {
        Verb::ClipShow => super::CLIP_SHOW_VERSION,
        Verb::NewNote => super::NEW_NOTE_VERSION,
        _ => return Ok(()),
    };
    if running().is_some_and(|build| build.supports_draft_protection()) {
        Ok(())
    } else {
        Err(message.into())
    }
}

pub(super) fn read(host: &Host) -> Value {
    // 可选诊断失败不改变已完成的就绪检查。
    query(host).map_or(Value::Null, |build| build.summary())
}

fn query(host: &Host) -> Option<VerifiedBuild> {
    let info = host.get::<AppInfo>("health/app-info").ok();
    verified(
        info,
        host.peer.registration.is_some(),
        host.check_owner().is_ok(),
    )
}

fn verified(info: Option<AppInfo>, registered: bool, same_owner: bool) -> Option<VerifiedBuild> {
    let host = info?.host;
    if !same_owner
        || registered != host.is_debug_configuration
        || host.assembly_version != host.file_version
    {
        return None;
    }
    let version = Version::parse(&host.file_version).ok()?;
    // 不回显任意预发布或构建元数据，只输出受支持的版本和运行时。
    if !version.pre.is_empty() || !version.build.is_empty() {
        return None;
    }
    let runtime = match host.runtime.as_str() {
        "gpui+rust" => "gpui+rust",
        "tauri+rust" => "tauri+rust",
        _ => return None,
    };
    Some(VerifiedBuild {
        version,
        runtime,
        registered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_exact_direct_references_including_overrides_and_scenes() {
        let mut catalog = Plugins::default();
        catalog.simulate_eaclip_install(Ok(Version::new(0, 34, 12)));
        let mut wheels = Wheels::default();
        let wheel = &mut wheels.wheels[0];
        let plugin = |v| ActionSpec::Plugin(PluginActionRef::eaclip(v));
        wheel.slots[0].action = plugin(Verb::CollectCopy);
        wheel.slots[1].label = Verb::CollectCopy.wheel_label().to_owned();
        wheel
            .copy_layout_to_application(None, "chrome.exe")
            .unwrap();
        let slots = &mut wheel.app_overrides[0].slots;
        slots[0].scene = Some("PRIVATE".into());
        slots[1].action = plugin(Verb::SavePageLink);
        let mut invalid = PluginActionRef::eaclip(Verb::SavePageLink);
        invalid.action_version += 1;
        slots[2].action = ActionSpec::Plugin(invalid);
        slots[3].action = plugin(Verb::ClipShow);
        let mut binding = crate::settings::defaults().remove(0);
        binding.action = plugin(Verb::SaveSelectedLink);
        binding.enabled = true;
        let mut disabled = binding.clone();
        disabled.enabled = false;
        let rows = saved_routes(&catalog, &[binding, disabled], &wheels);
        assert_eq!(rows.len(), HISTORY_VERBS.len() + WHEEL_VERBS.len());
        assert_eq!(rows[0]["action"], "file-menu");
        assert_eq!(rows[1]["action"], "clip-toggle");
        assert_eq!(rows[2]["action"], "search-toggle");
        for verb in HISTORY_VERBS.into_iter().chain(WHEEL_VERBS) {
            let row = rows.iter().find(|r| r["action"] == verb.id()).unwrap();
            let slots = match verb {
                Verb::CollectCopy => 2,
                Verb::SavePageLink | Verb::ClipShow => 1,
                _ => 0,
            };
            assert_eq!(
                *row,
                json!({
                    "action": verb.id(), "available": true, "wheelSlots": slots,
                    "enabledBindings": usize::from(verb == Verb::SaveSelectedLink),
                })
            );
        }
    }

    fn info(debug: bool) -> Value {
        json!({
            "clipHost": {
                "fileVersion": "0.34.11",
                "assemblyVersion": "0.34.11",
                "isDebugConfiguration": debug,
                "runtime": "gpui+rust",
                "path": "PRIVATE",
                "processId": 17
            },
            "quicker": {"connected": true}
        })
    }

    #[test]
    fn new_note_and_clip_show_require_a_verified_gpui_with_draft_protection() {
        for registered in [false, true] {
            let running = |version: &str, runtime: &str, same_owner| {
                let mut value = info(registered);
                value["clipHost"]["fileVersion"] = json!(version);
                value["clipHost"]["assemblyVersion"] = json!(version);
                value["clipHost"]["runtime"] = json!(runtime);
                verified(serde_json::from_value(value).ok(), registered, same_owner)
            };
            for (verb, expected) in [
                (Verb::NewNote, crate::eaclip::NEW_NOTE_VERSION),
                (Verb::ClipShow, crate::eaclip::CLIP_SHOW_VERSION),
            ] {
                let check = |host| check_draft_protection(verb, || host);
                check(running("0.34.13", "gpui+rust", true)).unwrap();
                check(running("0.35.0", "gpui+rust", true)).unwrap();
                for build in [
                    None,
                    running("0.34.12", "gpui+rust", true),
                    running("0.34.15", "tauri+rust", true),
                    running("0.34.15", "gpui+rust", false),
                    running("0.34.14-beta", "gpui+rust", true),
                ] {
                    assert_eq!(check(build).unwrap_err(), expected);
                }
            }
        }
    }

    #[test]
    fn existing_favorite_navigation_and_clip_toggle_skip_the_extra_probe() {
        for verb in [Verb::OpenFavorites, Verb::SearchFavorites, Verb::ClipToggle] {
            check_draft_protection(verb, || panic!("其他动作不额外查询宿主版本")).unwrap();
        }
    }

    #[test]
    #[ignore = "只读核对运行中 EaClip 的版本和运行时，不打开窗口或读取历史"]
    fn running_host_supports_clip_show() {
        let dir = crate::eaclip::root().unwrap();
        let peer = crate::eaclip::listener(&dir, true).unwrap().unwrap();
        let host = Host::new(&dir, peer);
        assert!(host.ready().unwrap());
        require_draft_protection(&host, Verb::ClipShow).unwrap();
    }

    #[test]
    fn only_verified_host_fields_are_reported() {
        for (registered, kind) in [(false, "installed"), (true, "registeredDev")] {
            let data = serde_json::from_value(info(registered)).unwrap();
            assert_eq!(
                verified(Some(data), registered, true).unwrap().summary(),
                json!({"kind":kind,"version":"0.34.11","runtime":"gpui+rust"})
            );
        }
        let mut release = info(false);
        release["clipHost"]["runtime"] = json!("tauri+rust");
        assert_eq!(
            verified(serde_json::from_value(release).ok(), false, true)
                .unwrap()
                .summary()["runtime"],
            "tauri+rust"
        );
    }

    #[test]
    fn changed_owner_incomplete_or_untrusted_build_metadata_never_leaks() {
        let read = |value| serde_json::from_value::<AppInfo>(value).ok();
        assert!(verified(read(info(true)), true, false).is_none());
        assert!(verified(read(info(true)), false, true).is_none());
        assert!(verified(None, true, true).is_none());
        for (field, value) in [
            ("assemblyVersion", json!("0.34.10")),
            ("fileVersion", Value::Null),
            ("isDebugConfiguration", json!("true")),
            ("runtime", json!("gpui+rust PRIVATE")),
        ] {
            let mut payload = info(true);
            payload["clipHost"][field] = value;
            assert!(verified(read(payload), true, true).is_none());
        }
        for bad in ["0.34", "PRIVATE", "1.2.3-PRIVATE", "1.2.3+PRIVATE"] {
            let mut payload = info(false);
            payload["clipHost"]["fileVersion"] = json!(bad);
            payload["clipHost"]["assemblyVersion"] = json!(bad);
            assert!(verified(read(payload), false, true).is_none());
        }
    }
}
