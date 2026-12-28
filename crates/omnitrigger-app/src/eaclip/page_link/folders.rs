use super::Folder;
use regex::Regex;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;
use unicode_width::UnicodeWidthStr;

const MAX_FOLDERS: usize = 1024;
const MAX_DEPTH: usize = 32;
const INVALID: &str = "EaClip 收藏夹结构或名称无效，未载入列表。";
const LIMIT: &str = "EaClip 收藏夹数量、层级或路径超出支持范围。";

fn valid(text: &str, limit: usize) -> bool {
    static CONTROL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").unwrap());
    !text.is_empty()
        && text.encode_utf16().take(limit + 1).count() <= limit
        && text.trim() == text
        && !CONTROL.is_match(text)
        && text.width() > 0
}

// EaClip 的 childrenById 已经补齐旧记录中仅有 parentId 的关系。同一文件夹
// 可能有多个父级。按菜单顺序使用首条可达路径，取出后不再展开，避免重复和环。
fn visit(
    ids: &[Value],
    path: &str,
    depth: usize,
    pending: &mut HashMap<&str, (&str, &[Value])>,
    folders: &mut Vec<Folder>,
) -> Result<(), String> {
    for value in ids {
        let id = value.as_str().ok_or(INVALID)?;
        let Some((title, children)) = pending.remove(id) else {
            // 普通收藏、缺失的引用或已访问的目录都不能新建一个保存目标。
            continue;
        };
        let title = title.nfc().collect::<String>().replace('/', "／");
        let label = if path.is_empty() {
            title
        } else {
            format!("{path} / {title}")
        };
        if depth > MAX_DEPTH || label.encode_utf16().count() > 512 {
            return Err(LIMIT.into());
        }
        folders.push(Folder {
            id: id.to_owned(),
            label: label.clone(),
        });
        visit(children, &label, depth + 1, pending, folders)?;
    }
    Ok(())
}

pub(super) fn parse(value: &Value) -> Result<Vec<Folder>, String> {
    let items = value["items"].as_object().ok_or(INVALID)?;
    let roots = value["orderedRootItems"].as_array().ok_or(INVALID)?;
    let edges = value["childrenById"].as_object().ok_or(INVALID)?;
    if items.len() > 65_536 || edges.len() > 65_536 || roots.len() > 65_536 {
        return Err(LIMIT.into());
    }
    let mut pending = HashMap::new();
    let mut references = roots.len();
    for (id, item) in items {
        if !item["isFolder"].as_bool().ok_or(INVALID)?
            || id.eq_ignore_ascii_case("root")
            || id == "__cea:detached-orphans"
        {
            continue;
        }
        let title = item["title"].as_str().ok_or(INVALID)?;
        if item["id"].as_str() != Some(id.as_str())
            || !item["parentId"].is_string()
            || !valid(id, 256)
            || !valid(title, 128)
        {
            return Err(INVALID.into());
        }
        let children = edges.get(id).and_then(Value::as_array).ok_or(INVALID)?;
        references += children.len();
        if pending.len() >= MAX_FOLDERS || references > 131_072 {
            return Err(LIMIT.into());
        }
        pending.insert(id.as_str(), (title, children.as_slice()));
    }
    let mut folders = Vec::new();
    visit(roots, "", 1, &mut pending, &mut folders)?;

    // 同一路径的不同身份按宿主顺序编号。标题里的斜线已转换为全角，
    // 所以自定义标题不能伪装成路径分隔符或编号。
    let mut groups = HashMap::<String, Vec<usize>>::new();
    for (index, folder) in folders.iter().enumerate() {
        groups.entry(folder.label.clone()).or_default().push(index);
    }
    for (label, group) in groups.into_iter().filter(|(_, group)| group.len() > 1) {
        for (n, &index) in group.iter().enumerate() {
            folders[index].label = format!("[{}/{}] {label}", n + 1, group.len());
        }
    }
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tree() -> Value {
        json!({"items": {}, "orderedRootItems": [], "childrenById": {}})
    }

    fn add(tree: &mut Value, id: &str, title: &str, parent: &str) {
        tree["items"][id] = json!({"id": id, "parentId": parent, "title": title, "isFolder": true});
        tree["childrenById"][id] = json!([]);
        let order = if parent.is_empty() {
            &mut tree["orderedRootItems"]
        } else {
            &mut tree["childrenById"][parent]
        };
        order.as_array_mut().unwrap().push(json!(id));
    }

    #[test]
    fn follows_ordered_edges_once_without_projecting_content_or_orphans() {
        let mut value = tree();
        add(&mut value, "b", "项目", "");
        add(&mut value, "a", "资料", "");
        add(&mut value, "shared", "收藏", "a");
        add(&mut value, "lost", "不可达", "a");
        value["items"]["text"] = json!({"id":"text", "isFolder":false, "title":"不应展示"});
        value["childrenById"]["b"] = json!(["text", "missing", "shared", "shared"]);
        value["childrenById"]["shared"] = json!(["b"]);
        value["childrenById"]["a"] = json!(["shared"]);
        for reserved in ["Root", "__cea:detached-orphans"] {
            add(&mut value, reserved, "虚拟节点", "");
        }
        let folders = parse(&value).unwrap();
        assert_eq!(
            folders
                .iter()
                .map(|f| (f.id.as_str(), f.label.as_str()))
                .collect::<Vec<_>>(),
            [("b", "项目"), ("shared", "项目 / 收藏"), ("a", "资料")]
        );
    }

    #[test]
    fn duplicate_paths_and_literal_separators_remain_distinct() {
        let mut value = tree();
        add(&mut value, "p", "项目", "");
        add(&mut value, "a", "资料", "p");
        add(&mut value, "b", "资料", "p");
        add(&mut value, "c", "项目 / 资料", "");
        let folders = parse(&value).unwrap();
        assert_eq!(folders[1].label, "[1/2] 项目 / 资料");
        assert_eq!(folders[2].label, "[2/2] 项目 / 资料");
        assert_eq!(folders[3].label, "项目 ／ 资料");
        assert_eq!(folders[2].id, "b");
    }

    #[test]
    fn malformed_identity_and_misleading_names_fail_without_echoing_data() {
        assert_eq!(parse(&json!({"error": "private"})).unwrap_err(), INVALID);
        assert!(parse(&tree()).unwrap().is_empty());
        let mut value = tree();
        add(&mut value, "f", "示例", "");
        for title in [
            "",
            " ",
            "a\u{202e}b",
            "a\u{200b}b",
            "a\nb",
            &"名".repeat(129),
        ] {
            value["items"]["f"]["title"] = json!(title);
            assert_eq!(parse(&value).unwrap_err(), INVALID);
        }
        value["items"]["f"]["title"] = json!("示例");
        value["items"]["f"]["id"] = json!("other");
        assert_eq!(parse(&value).unwrap_err(), INVALID);
        value["items"]["f"]["id"] = json!("f");
        value["childrenById"]["f"] = json!([false]);
        assert_eq!(parse(&value).unwrap_err(), INVALID);
    }

    #[test]
    fn rejects_excessive_depth_or_count_instead_of_offering_a_partial_list() {
        let mut nested = tree();
        let mut parent = String::new();
        for n in 0..=MAX_DEPTH {
            let id = n.to_string();
            add(&mut nested, &id, "层", &parent);
            parent = id;
        }
        assert_eq!(parse(&nested).unwrap_err(), LIMIT);
        let mut wide = tree();
        for n in 0..MAX_FOLDERS {
            add(&mut wide, &n.to_string(), "目录", "");
        }
        assert_eq!(parse(&wide).unwrap().len(), MAX_FOLDERS);
        add(&mut wide, "more", "额外", "");
        assert_eq!(parse(&wide).unwrap_err(), LIMIT);
    }
}
