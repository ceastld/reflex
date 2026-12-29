use super::*;
use crate::execution::{ExecutionEvent, ExecutionOutcome};

fn sample(invocation: u64) -> Hit {
    let mut route = hit_route::Route::panel(eaclip::Verb::FileMenu);
    route.submitted(8, invocation);
    Hit {
        time: "11:23".into(),
        caps: Vec::new(),
        message: "自定义名称".into(),
        source: HitSource::Wheel,
        route,
        cell: None,
    }
}

#[test]
fn only_the_original_hit_in_the_main_executor_receives_the_reply() {
    let mut hits = VecDeque::from([sample(2), sample(1)]);
    let mut event = ExecutionEvent {
        id: 8,
        invocation_id: 1,
        outcome: ExecutionOutcome::HostReply(Ok("private")),
    };
    finish(&mut hits, true, &event);
    assert!(hits
        .iter()
        .all(|hit| hit.route.status() == Some("等待回执")));
    finish(&mut hits, false, &event);
    assert_eq!(hits[1].route.status(), Some("已接收"));
    for term in ["eaclip", "文件菜单", "已接收", "自定义名称"] {
        assert!(hits[1].matches_search(&trigger_browse::normalize_query(term)));
    }
    assert!(!hits[1].matches_search("private"));
    assert_eq!(hits[0].route.status(), Some("等待回执"));
    hits.pop_back();
    event.outcome = ExecutionOutcome::HostReply(Err("private".into()));
    finish(&mut hits, false, &event);
    assert_eq!(hits[0].route.status(), Some("等待回执"));
    event.invocation_id = 2;
    finish(&mut hits, false, &event);
    assert_eq!(hits[0].route.status(), Some("未确认"));
    assert!(!hits[0].matches_search("private"));
}
