//! 触发器页设计预览的数据导出：`--export-trigger-preview <文件>`。
//!
//! 预览（`design/`）只负责绘制和交互状态；行摘要、筛选维度、键位布局、
//! 每条触发器点亮的键位与鼠标部位、配色与图标都由这里按应用的同一套代码计算，
//! 避免预览与实际界面各自维护一份规则。

use serde_json::{json, Value};

use crate::settings::{self, ActionSpec, Binding};
use crate::trigger_browse::{Facet, GroupBy, Row, Terminal};
use crate::trigger_input_map::{self, MousePart, KEYBOARD};

const FORMAT: u32 = 1;

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

fn tokens() -> Value {
    let dark: serde_json::Map<_, _> = crate::theme::TOKENS
        .iter()
        .map(|(name, color)| (name.to_string(), json!(hex(*color))))
        .collect();
    let light: serde_json::Map<_, _> = crate::theme::TOKENS
        .iter()
        .map(|(name, color)| {
            (
                name.to_string(),
                json!(hex(crate::theme::light_color(*color))),
            )
        })
        .collect();
    json!({
        "dark": dark,
        "light": light,
        "ui_font": crate::theme::UI_FONT,
        "mono_font": crate::theme::MONO_FONT,
    })
}

fn token_name(color: u32) -> &'static str {
    crate::theme::TOKENS
        .iter()
        .find(|(_, value)| *value == color)
        .map(|(name, _)| *name)
        .unwrap_or("TEXT")
}

// 本机网页和文件预览只共用结构化的组合、键位和筛选项。桌面搜索串会包含备注、
// 命令与网址等内容，不能作为网页搜索索引。
fn public_fields(binding: &Binding, summary: &Row, caps: &[crate::theme::Cap]) -> Value {
    let (glyph, tint) = crate::action_look(&binding.action);
    let prefix_len = crate::prefix_caps(&binding.spec).len();
    let key_slots: Vec<u16> = match summary.terminal {
        Terminal::Key(key) => KEYBOARD
            .iter()
            .filter(|slot| trigger_input_map::slot_accepts(slot.vk, key))
            .map(|slot| slot.vk)
            .collect(),
        _ => Vec::new(),
    };
    let held_slots: Vec<u16> = KEYBOARD
        .iter()
        .filter(|slot| {
            summary
                .held_keys
                .iter()
                .any(|&held| trigger_input_map::slot_accepts(slot.vk, held))
        })
        .map(|slot| slot.vk)
        .collect();
    let single = [summary];
    let mut mouse_terminal = Vec::new();
    let mut mouse_prefix = Vec::new();
    for part in MousePart::ALL {
        let count = trigger_input_map::part_count(&single, part);
        if count.terminal > 0 {
            mouse_terminal.push(part.label());
        }
        if count.prefix > 0 {
            mouse_prefix.push(part.label());
        }
    }
    json!({
        "enabled": binding.enabled,
        "icon": glyph.path(),
        "tint": token_name(tint),
        "caps": caps.iter().enumerate().map(|(index, cap)| json!({
            "label": cap.label.as_ref(),
            "mouse": cap.mouse,
            "prefix": index < prefix_len,
            "arrow": cap.arrow.map(|arrow| arrow.path()),
            // 位置条件的键帽只写位置名称，完整尺寸放在提示里。
            "title": binding.spec.conditions.get(index).map(crate::trigger_conditions::condition_label),
        })).collect::<Vec<_>>(),
        "chord": summary.chord,
        "prefix": summary.prefix,
        "facets": {
            "input": summary.input.label(),
            "action": summary.action.label(),
            "scope": summary.scope.label(),
            "status": summary.status.label(),
        },
        "key_terminal": matches!(summary.terminal, Terminal::Key(_)),
        "key_slots": key_slots,
        "held_slots": held_slots,
        "mouse_terminal": mouse_terminal,
        "mouse_prefix": mouse_prefix,
    })
}

fn row(binding: &Binding) -> Value {
    // 预览不连接动作服务，按动作可用处理；不可用原因只在应用内显示。
    let summary = crate::browse_row(binding, true);
    let (detail, detail_color) = crate::row_detail(binding, None);
    let mut value = public_fields(binding, &summary, &crate::theme::caps_for(&binding.spec));
    value["id"] = json!(summary.id);
    value["name"] = json!(binding.message);
    value["detail"] = json!(detail);
    value["detail_color"] = json!(token_name(detail_color));
    value["text"] = json!(summary.text);
    value
}

fn web_title(action: &ActionSpec) -> String {
    let kind = crate::trigger_browse::action_kind(action).label();
    match action {
        ActionSpec::SendShortcut(shortcut) => format!("{kind} · {}", shortcut.display()),
        ActionSpec::ShowWheel(reference) => format!("{kind} · {}", reference.wheel_id),
        ActionSpec::Window(window) => format!("{kind} · {}", window.display()),
        ActionSpec::Browser(browser) => format!("{kind} · {}", browser.label()),
        ActionSpec::Plugin(reference) => crate::eaclip::Verb::from_reference(reference)
            .map(|verb| format!("EaClip · {}", verb.wheel_label()))
            .unwrap_or_else(|| kind.to_owned()),
        _ => kind.to_owned(),
    }
}

fn web_scope(binding: &Binding) -> String {
    let spec = &binding.spec;
    let sources = &binding.context.scopes;
    let mut labels = Vec::new();
    if let (Some(scene), _) = binding.context.authored(spec) {
        labels.push(format!("场景 {scene}"));
    }
    // 展示与场景合并后的实际范围。若仍使用应用集合，一并列出展开的进程名。
    if !spec.process_scope.is_global() {
        labels.push(settings::process_scope_detail(
            &spec.process_scope,
            sources.process.as_ref(),
        ));
    }
    if !spec.pointer_scope.is_global() {
        labels.push(format!(
            "指针窗口：{}",
            settings::process_scope_detail(&spec.pointer_scope, sources.pointer.as_ref())
        ));
    }
    if labels.is_empty() {
        crate::trigger_browse::scope_kind(spec).label().to_owned()
    } else {
        labels.join(" · ")
    }
}

fn web_row(binding: &Binding) -> Value {
    let summary = crate::browse_row(binding, true);
    let caps = crate::theme::caps_for(&binding.spec);
    let mut value = public_fields(binding, &summary, &caps);
    let name = web_title(&binding.action);
    let detail = web_scope(binding);
    let mut text = format!(
        "#{} {name} {detail} {} {}",
        summary.id,
        summary.action.label(),
        summary.input.label()
    );
    for cap in &caps {
        text.push(' ');
        text.push_str(&cap.label);
        if let Some(title) = &cap.title {
            text.push(' ');
            text.push_str(title);
        }
    }
    // 绑定标识可超过 JavaScript 安全整数。手势只发送引擎已归一化的形状。
    value["id"] = json!(summary.id.to_string());
    value["name"] = json!(name);
    value["detail"] = json!(detail);
    value["detail_color"] = json!(token_name(crate::theme::TEXT_DIM));
    value["text"] = json!(text.to_lowercase());
    value["editable"] = json!(crate::web_workspace::web_editable(binding));
    value["portableGesture"] = json!(crate::sync_client::is_portable_gesture(binding));
    value["gesture"] = match &binding.spec.activation {
        omnitrigger_core::Activation::Gesture { shape, .. } => json!(shape.points()),
        _ => Value::Null,
    };
    value
}

pub(crate) fn web_rows(config: &settings::TriggerConfiguration) -> Vec<Value> {
    config.bindings.iter().map(web_row).collect()
}

/// 导出预览所需的全部数据。
pub fn export(bindings: &[Binding]) -> Value {
    let facets: Vec<Value> = Facet::ALL
        .into_iter()
        .map(|facet| {
            json!({
                "key": match facet {
                    Facet::Input => "input",
                    Facet::Action => "action",
                    Facet::Scope => "scope",
                    Facet::Status => "status",
                },
                "label": facet.label(),
                "options": facet.options().into_iter().map(|value| value.label()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let group_by: Vec<Value> = GroupBy::ALL
        .into_iter()
        .map(|group| {
            json!({
                "key": match group {
                    GroupBy::Prefix => "prefix",
                    GroupBy::Action => "action",
                    GroupBy::Scope => "scope",
                    GroupBy::Input => "input",
                    GroupBy::None => "none",
                },
                "label": group.label(),
            })
        })
        .collect();
    let icons: serde_json::Map<_, _> = crate::assets::icon_svgs()
        .map(|(path, svg)| (path.to_string(), json!(svg)))
        .collect();
    json!({
        "format": FORMAT,
        "tokens": tokens(),
        "icons": icons,
        "facets": facets,
        "group_by": group_by,
        "keyboard": {
            "width": trigger_input_map::KEYBOARD_WIDTH,
            "height": trigger_input_map::KEYBOARD_HEIGHT,
            "slots": KEYBOARD.iter().map(|slot| json!({
                "vk": slot.vk, "label": slot.label, "x": slot.x, "y": slot.y, "w": slot.w,
            })).collect::<Vec<_>>(),
        },
        "mouse_parts": MousePart::ALL.iter().map(|part| part.label()).collect::<Vec<_>>(),
        "rows": bindings.iter().map(row).collect::<Vec<_>>(),
    })
}

/// 读取当前配置并写出预览数据；与 `--config`、`--profile` 组合使用。
pub fn cli(arguments: &[String]) -> Option<Result<String, String>> {
    let index = arguments
        .iter()
        .position(|argument| argument == "--export-trigger-preview")?;
    Some((|| {
        let path = arguments
            .get(index + 1)
            .filter(|path| !path.starts_with("--"))
            .ok_or("--export-trigger-preview 后需要输出文件路径。")?;
        let bindings = crate::settings::load()?;
        let text = serde_json::to_string_pretty(&export(&bindings)).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|error| format!("写入 {path} 失败：{error}"))?;
        Ok(format!(
            "已导出 {} 条触发器的预览数据：{path}（配置 {}）",
            bindings.len(),
            crate::settings::path().display()
        ))
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_rows_keep_exact_ids_resolved_scenes_and_normalized_gestures() {
        let bindings = settings::decode_for_tests(
            &json!({
                "version": 25,
                "app_sets": {"tools": ["notepad"]},
                "scenes": {"browser": {"process_scope": {"allow": ["chrome"]}}},
                "bindings": [{
                    "id": u64::MAX, "held": [], "enabled": true, "scene": "browser",
                    "pointer_scope": {"deny": ["@tools"]},
                    "activation": {"kind":"gesture", "value": {
                        "button": {"kind":"right"}, "path":["down", "right"]
                    }},
                    "message": "private-note",
                    "action": {"kind":"send_shortcut", "keys":[162,67]}
                }]
            })
            .to_string(),
        );
        let config = settings::TriggerConfiguration {
            bindings,
            scenes: Default::default(),
            excluded_applications: Default::default(),
        };
        let rows = web_rows(&config);
        let view = &rows[0];
        assert_eq!(view["id"], u64::MAX.to_string());
        assert_eq!(view["editable"], true);
        assert_eq!(view["name"], "发送快捷键 · Ctrl+C");
        assert_eq!(view["facets"]["scope"], "指定应用");
        let text = view["text"].as_str().unwrap();
        for term in [
            "手势",
            "右键",
            "ctrl+c",
            "场景 browser",
            "chrome",
            "@tools",
            "notepad",
        ] {
            assert!(text.contains(term), "{term}");
        }
        assert!(!view.to_string().contains("private-note"));
        let binding = &config.bindings[0];
        let omnitrigger_core::Activation::Gesture { shape, .. } = binding.spec.activation else {
            panic!("应为手势")
        };
        assert_eq!(view["gesture"], json!(shape.points()));
        let exported = row(binding);
        for key in [
            "caps",
            "chord",
            "prefix",
            "facets",
            "mouse_terminal",
            "key_slots",
        ] {
            assert_eq!(view[key], exported[key]);
        }
    }

    #[test]
    fn web_rows_do_not_expose_private_actions_or_reuse_desktop_search_text() {
        let mut binding = settings::defaults().remove(0);
        binding.message = "private-note".into();
        binding.action = ActionSpec::Command(crate::execution::CommandAction {
            program: "private-program.exe".into(),
            args: vec!["private-argument".into()],
            working_directory: Some("private-directory".into()),
        });
        assert!(row(&binding)["text"]
            .as_str()
            .unwrap()
            .contains("private-program"));
        let view = web_row(&binding);
        assert_eq!(view["name"], "运行程序");
        assert_eq!(view["editable"], false);
        assert_eq!(view["gesture"], Value::Null);
        assert!(!view.to_string().contains("private-"));

        let mut menu = crate::plugins::PluginActionRef::eaclip(crate::eaclip::Verb::FileMenu);
        binding.action = ActionSpec::Plugin(menu.clone());
        let file_menu = web_row(&binding);
        assert_eq!(file_menu["name"], "EaClip · 文件菜单");
        assert_eq!(file_menu["editable"], true);
        menu.parameters
            .insert("private-key".into(), json!("private-value"));
        binding.action = ActionSpec::Plugin(menu);
        let custom = web_row(&binding);
        assert_eq!(custom["name"], "插件");
        assert_eq!(custom["editable"], false);
        assert!(!custom.to_string().contains("private-"));

        binding.action = ActionSpec::ShowWheel(crate::wheels::WheelActionRef {
            wheel_id: "chrome-wheel".into(),
        });
        let wheel = web_row(&binding);
        assert_eq!(wheel["name"], "轮盘 · chrome-wheel");
        assert_eq!(wheel["editable"], true);
    }

    #[test]
    fn fixture_export_lights_the_same_keys_as_the_keyboard_view() {
        let bindings = crate::settings::decode_for_tests(include_str!(
            "../../../tests/fixtures/profiles/ui-browse/bindings.json"
        ));
        let value = export(&bindings);
        let rows = value["rows"].as_array().unwrap();
        assert_eq!(rows.len(), bindings.len());
        // 预览按行数据汇总出的键位，应与应用键盘视图在“全部层”下标出的一致。
        let summaries: Vec<_> = bindings
            .iter()
            .map(|binding| crate::browse_row(binding, true))
            .collect();
        let refs: Vec<_> = summaries.iter().collect();
        let view = trigger_input_map::keyboard_view(&refs, None, None);
        let mut exported: Vec<u16> = rows
            .iter()
            .flat_map(|row| row["key_slots"].as_array().unwrap().clone())
            .map(|vk| vk.as_u64().unwrap() as u16)
            .collect();
        exported.sort_unstable();
        exported.dedup();
        let mut bound = view.bound.clone();
        bound.sort_unstable();
        assert_eq!(exported, bound);
        let capslock = rows.iter().find(|row| row["id"] == 1).unwrap();
        assert_eq!(capslock["chord"], json!(["capslock", "o"]));
        assert_eq!(capslock["held_slots"], json!([0x14]));
        assert!(value["icons"][rows[0]["icon"].as_str().unwrap()].is_string());
        assert!(value["tokens"]["dark"]["ACCENT"].is_string());
    }

    #[test]
    fn committed_design_data_matches_the_app_export() {
        let bindings = crate::settings::decode_for_tests(include_str!(
            "../../../tests/fixtures/profiles/ui-browse/bindings.json"
        ));
        let committed: Value =
            serde_json::from_str(include_str!("../../../design/data/ui-browse.json")).unwrap();
        assert!(
            committed == export(&bindings),
            "design/data/ui-browse.json 已过期：在 design 目录运行 npm run export 重新导出。"
        );
    }
}
