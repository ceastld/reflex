use super::*;

fn packets(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    trace
}

fn check_hook(template: GestureShape, points: &[(i32, i32)]) {
    let trace = packets(points);
    let saved = trace.shape().unwrap();
    let ending = trace.ending();
    assert_eq!(ending, GestureEnding::Hook, "{points:?}");
    assert_eq!(trace.correction(), None);
    assert_eq!(
        ending.compare(&template, &saved),
        Err(GestureMismatch::ExtraTurn)
    );
    assert_eq!(ending.score(&template, &saved), 0);
    assert_eq!(ending.score(&saved, &saved), 1000);
    check_release_packets(middle_engine([template]), points, &[]);
    check_release_packets(middle_engine([template, saved]), points, &[2]);
}

#[test]
fn identical_samples_distinguish_a_single_retrace_from_a_hook() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    for x in [18, 22] {
        let single = [(0, 0), (10, 20), (20, 0), (x, 4)];
        let hook = [(0, 0), (10, 20), (20, 0), (20, 2), (x, 2), (x, 4)];
        // 两个中间点都在采样间距内，保存的整笔相同，只有原包能区分尾钩。
        let trace = packets(&single);
        assert_eq!(trace.ending(), GestureEnding::Normal);
        assert_eq!(trace.shape(), packets(&hook).shape());
        check_release_packets(middle_engine([paste]), &single, &[1]);
        check_hook(paste, &hook);
    }
}

#[test]
fn a_hook_survives_one_pixel_steps_repeated_packets_and_mirroring() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let hook = [
        (0, 0),
        (10, 20),
        (20, 0),
        (20, 1),
        (20, 2),
        (21, 2),
        (21, 2),
        (22, 2),
        (22, 3),
        (22, 4),
        (22, 4),
    ];
    check_hook(paste, &hook);
    check_hook(paste.reversed(), &hook.map(|(x, y)| (20 - x, y)));
}

#[test]
fn a_hook_can_span_several_samples_on_either_axis() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let sparse = [(0, 0), (12, 24), (24, 0), (24, 2), (27, 2), (27, 5)];
    let dense = [
        (0, 0),
        (12, 24),
        (24, 0),
        (24, 1),
        (24, 2),
        (25, 2),
        (26, 2),
        (27, 2),
        (27, 3),
        (27, 4),
        (27, 5),
    ];
    let sideways =
        GestureShape::from_polyline(&PASTE.iter().map(|&(x, y)| (y, x)).collect::<Vec<_>>())
            .unwrap();
    for points in [&sparse[..], &dense] {
        assert!(paste.match_score(&packets(points).shape().unwrap()) >= GESTURE_ACCEPT);
        check_hook(paste, points);
        check_hook(
            sideways,
            &points.iter().map(|&(x, y)| (y, x)).collect::<Vec<_>>(),
        );
    }
}

#[test]
fn stair_steps_on_an_arc_and_one_pixel_drift_are_not_hooks() {
    let arc = [
        (6, -6),
        (4, -7),
        (-2, -6),
        (-2, -5),
        (-7, -2),
        (-4, -2),
        (-6, 3),
        (-3, 5),
        (0, 6),
        (3, 8),
        (3, 6),
        (6, 6),
        (6, 4),
    ];
    let trace = packets(&arc);
    assert_eq!(trace.ending(), GestureEnding::Normal);
    assert!(trace.correction().is_some());
    let drift = [(0, 0), (10, 20), (20, 0), (20, 2), (21, 2), (21, 4)];
    assert_eq!(packets(&drift).ending(), GestureEnding::Normal);
}
