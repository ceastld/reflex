//! 本机直接核对只使用当前轮盘的候选。每个候选都作为原方案行，不另带补选。
use super::*;

fn assemble(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
    entries: &[Value],
) -> Option<(Change, Picks)> {
    let change = plan(wheel, bindings, excluded, entries).ok()?;
    let picks = change.quick_picks(Extras::default())?;
    picks.skipped.is_empty().then_some((change, picks))
}

// 先按完整布局分批。单个布局超过上限时才在布局内拆分。
fn split_layouts<T>(layouts: impl IntoIterator<Item = Vec<T>>) -> Vec<Vec<T>> {
    let mut batches = Vec::new();
    let mut next = Vec::new();
    for layout in layouts {
        if !next.is_empty() && next.len() + layout.len() > MAX_BATCH {
            batches.push(std::mem::take(&mut next));
        }
        for item in layout {
            next.push(item);
            if next.len() == MAX_BATCH {
                batches.push(std::mem::take(&mut next));
            }
        }
    }
    if !next.is_empty() {
        batches.push(next);
    }
    batches
}

pub(in crate::reflex_home) fn local_batches(
    wheel: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
) -> Vec<(Change, Picks)> {
    let mut layouts = BTreeMap::<usize, Vec<Value>>::new();
    let mut seen = HashSet::new();
    for candidate in candidates(wheel, bindings, excluded) {
        let row = &candidate.row;
        if matches!(
            row.route,
            Route::EaClip(Verb::NewNote | Verb::SearchFavorites | Verb::ReopenList)
        ) || row.quick_replacement(wheel).is_none()
            || !seen.insert((candidate.layout, row.position.ring, row.position.sector))
        {
            continue;
        }
        layouts
            .entry(candidate.layout)
            .or_default()
            .push(candidate.entry);
    }
    split_layouts(layouts.into_values())
        .into_iter()
        .filter_map(|entries| assemble(wheel, bindings, excluded, &entries))
        .collect()
}

/// 只延续刚才预选中的同一批旧调用。已保存、被排除或来源变化的格子不再列出。
pub(in crate::reflex_home) fn remaining_batch(
    previous: &Change,
    quick: &Picks,
    saved: &WheelDefinition,
    bindings: &[settings::Binding],
    excluded: &ExcludedApplications,
) -> Option<(Change, Picks)> {
    if saved.id != previous.before.id || !quick.valid_notes(previous) {
        return None;
    }
    let selected = quick.all_selected(&previous.rows);
    let effective = previous.effective_rows(quick);
    let targets = quick.all_selected(&effective);
    let entries: Vec<_> = candidates(saved, bindings, excluded)
        .into_iter()
        .filter(|candidate| {
            let row = &candidate.row;
            let Some(i) = selected.iter().position(|old| *old == row) else {
                return false;
            };
            row.quick_replacement(saved).is_some_and(|replacement| {
                replacement.1 == targets[i].route
                    && Some(replacement) == row.quick_replacement(&previous.before)
            })
        })
        .map(|c| c.entry)
        .collect();
    assemble(saved, bindings, excluded, &entries)
}

#[test]
fn a_large_layout_is_split_without_losing_positions_or_breaking_its_neighbors() {
    let batches = split_layouts([(0..20).collect(), (20..93).collect(), (93..120).collect()]);
    assert_eq!(
        batches.iter().map(Vec::len).collect::<Vec<_>>(),
        [20, 32, 32, 9, 27]
    );
    assert!(batches.into_iter().flatten().eq(0..120));
}
