use crate::wheel_workspace::chrome_picker::{eaclip_request, ChromeTarget};
use crate::wheels::WheelDefinition;

pub(super) struct SearchWheel {
    pub(super) id: String,
    pub(super) name: String,
    id_key: String,
    name_key: String,
    chrome: ChromeTarget,
}

impl SearchWheel {
    pub(super) fn from_workspace(wheel: &WheelDefinition, workspace: &crate::Workspace) -> Self {
        Self::new(wheel, ChromeTarget::from_workspace(wheel, workspace))
    }

    #[cfg(test)]
    pub(super) fn from_definition(wheel: &WheelDefinition) -> Self {
        Self::new(wheel, ChromeTarget::new(wheel, &[], &Default::default()))
    }

    fn new(wheel: &WheelDefinition, chrome: ChromeTarget) -> Self {
        Self {
            chrome,
            id: wheel.id.clone(),
            name: wheel.name.clone(),
            id_key: wheel.id.to_lowercase(),
            name_key: wheel.name.to_lowercase(),
        }
    }
}

pub(super) fn chrome_destinations(wheels: &[SearchWheel], term: &str) -> Vec<super::Destination> {
    let Some(requested) = eaclip_request(term) else {
        return Vec::new();
    };
    let mut targets: Vec<_> = wheels.iter().map(|wheel| &wheel.chrome).collect();
    targets.sort_by_key(|target| target.priority());
    targets
        .into_iter()
        .map(|source| super::Destination::ChromeWheel {
            source: source.clone(),
            requested: requested.clone(),
        })
        .collect()
}

pub(super) fn matching_wheels<'a>(wheels: &'a [SearchWheel], query: &str) -> Vec<&'a SearchWheel> {
    let query = query.to_lowercase();
    let mut matches: Vec<_> = wheels
        .iter()
        .filter(|wheel| {
            query
                .split_whitespace()
                .all(|word| wheel.name_key.contains(word) || wheel.id_key.contains(word))
        })
        .collect();
    matches.sort_by_key(|wheel| {
        super::title_rank(&wheel.name_key, &query).min(super::title_rank(&wheel.id_key, &query))
    });
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        eaclip::Verb,
        quick_search::{Destination, Results, SearchIndex},
        settings::ActionSpec,
        wheels::{WheelActionRef, Wheels},
    };

    #[test]
    fn chrome_wheel_results_prefer_usable_layouts_and_disambiguate_duplicate_names() {
        let mut source = Wheels::default().wheels.remove(0);
        source.app_overrides.clear();
        source.name = "工作".into();
        let mut trigger = crate::settings::defaults().remove(0);
        trigger.spec.process_scope = Default::default();
        let mut index = SearchIndex::default();
        for (id, existing, enabled) in [
            ("unbound", false, false),
            ("dormant", true, false),
            ("bound", false, true),
            ("configured", true, true),
        ] {
            let mut w = source.clone();
            w.id = id.into();
            if existing {
                w.copy_layout_to_application(None, "Chrome.EXE").unwrap();
            }
            trigger.enabled = enabled;
            trigger.action = ActionSpec::ShowWheel(WheelActionRef {
                wheel_id: w.id.clone(),
            });
            let target = ChromeTarget::new(&w, std::slice::from_ref(&trigger), &Default::default());
            index.wheels.push(SearchWheel::new(&w, target));
        }
        for query in [
            "Chrome轮盘",
            "配置 Chrome 轮盘",
            "配置 Chrome轮盘",
            "配置Chrome  轮盘",
            "Chrome　 轮盘",
            "ｃＨｒｏｍｅ　轮盘：",
            " Chrome Wheel ",
        ] {
            let Results::Destinations(items) = index.results(query) else {
                panic!("{query}")
            };
            let ids: Vec<_> = items
                .iter()
                .map(|item| {
                    let Destination::ChromeWheel { source, requested } = item else {
                        panic!("不是选择器")
                    };
                    assert!(requested.is_empty());
                    let (title, detail) = source.labels(requested, true);
                    assert!(title.contains(&source.id));
                    assert_eq!(
                        detail.contains("已有组合"),
                        matches!(source.id.as_str(), "bound" | "configured")
                    );
                    source.id.as_str()
                })
                .collect();
            assert_eq!(ids, ["configured", "bound", "dormant", "unbound"]);
        }
        assert!(
            matches!(index.results("轮盘: 工作"), Results::Destinations(items)
            if items.len()==4 && items.iter().all(|d| matches!(d, Destination::Wheel(_))))
        );
    }

    #[test]
    fn chrome_wheel_requests_are_explicit_non_executable_and_all_or_nothing() {
        let wheel = Wheels::default().wheels.remove(0);
        let index = SearchIndex {
            wheels: vec![SearchWheel::from_definition(&wheel)],
            ..Default::default()
        };
        for query in [
            "Chrome轮盘: wjcd jtb",
            "chrome 轮盘：文件菜单，剪贴板、文件菜单",
            "Chrome Wheel: WjCd,JtB",
        ] {
            assert!(
                matches!(index.results(query), Results::Destinations(items) if matches!(
                    items.as_slice(), [Destination::ChromeWheel {requested, ..}]
                    if requested == &[Verb::FileMenu, Verb::ClipToggle]
                )),
                "{query}"
            );
        }
        assert!(matches!(
            index.results("Chrome轮盘: sqcd dksc sssc xjbj xzlj sdscwz wysc xzsc 新建笔记"),
            Results::Destinations(items) if matches!(
                items.as_slice(), [Destination::ChromeWheel {requested, ..}]
                if requested == &[Verb::Bookmarks, Verb::OpenFavorites, Verb::SearchFavorites,
                    Verb::NewNote, Verb::SaveSelectedLink, Verb::SaveTypedLink,
                    Verb::SavePageLink, Verb::CollectSelection]
            )
        ));
        for query in [
            "Chrome轮盘: ,",
            "Chrome轮盘: xjbj wjsc",
            "Chrome轮盘: sqcd cklb",
            "Chrome轮盘: wjcd 其他动作",
            "Chrome轮盘: 剪贴",
            "Chrome轮盘: fzsc",
            "Chrome轮盘: menu file",
        ] {
            assert!(
                matches!(index.results(query), Results::Destinations(items) if items.is_empty()),
                "{query}"
            );
        }
    }

    #[test]
    fn wheel_search_ranks_exact_names_and_matches_case_insensitive_ids() {
        let base = crate::wheels::Wheels::default().wheels.remove(0);
        let preview = WheelDefinition {
            id: "orbit-preview".into(),
            name: "编辑轨道预览".into(),
            ..base.clone()
        };
        let wheels = [
            SearchWheel::from_definition(&preview),
            SearchWheel::from_definition(&base),
        ];
        for (query, expected) in [
            ("编辑轨道", vec!["orbit-edit", "orbit-preview"]),
            ("ORBIT-Edit", vec!["orbit-edit"]),
            ("预览 ORBIT", vec!["orbit-preview"]),
            ("无对应轮盘", vec![]),
        ] {
            assert_eq!(
                matching_wheels(&wheels, query)
                    .into_iter()
                    .map(|wheel| wheel.id.as_str())
                    .collect::<Vec<_>>(),
                expected,
                "{query}",
            );
        }
    }
}
