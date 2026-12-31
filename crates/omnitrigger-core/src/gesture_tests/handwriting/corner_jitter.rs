use super::*;

const FIRST_LEG: [(i32, i32); 5] = [(24, 12), (12, 14), (10, 10), (0, 12), (0, 0)];

#[test]
fn a_small_wobble_on_either_leg_preserves_the_corner_and_saved_stroke() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let back = templates[2];
    for points in [
        FIRST_LEG,
        [(24, 12), (0, 12), (-2, 7), (2, 6), (0, 0)],
        [(22, 10), (12, 12), (9, 8), (0, 10), (0, 0)],
    ] {
        // 沿主轴一直向前，横向各偏 2 px。保留实收包，不插值。
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        let (full, retry) = trace.shape_with_correction().unwrap();
        assert_eq!(back.compare_stroke(&full), Err(GestureMismatch::ExtraTurn));
        assert!(!back.same_template(&full) && !full.same_template(&back));
        let Some(retry @ GestureCorrection::CornerJitter { .. }) = retry else {
            panic!("未复核短直角 {points:?}");
        };
        assert!(retry.score(&back) >= GESTURE_ACCEPT);
        check_release_packets(middle_engine(templates), &points, &[3]);
        check_release_packets(middle_engine([back, full]), &points, &[2]);
        check_unavailable_corner(&points);
    }
}

#[test]
fn corner_jitter_preserves_axis_order_and_direction() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let up_left = GestureShape::from_polyline(&[(100, 200), (100, 0), (0, 0)]).unwrap();
    let transposed = FIRST_LEG.map(|(x, y)| (y, x));
    check_release_packets(middle_engine([back, up_left]), &transposed, &[2]);
    let mut reversed = FIRST_LEG;
    reversed.reverse();
    check_release_packets(middle_engine([back, up_left]), &reversed, &[]);
}

#[test]
fn corner_jitter_cannot_hide_a_short_body_a_large_fold_or_a_hook() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    // 抖动增加的路程不能把 21 + 10 px 补足到 32 px。
    let short = [(21, 10), (12, 12), (9, 8), (0, 10), (0, 0)];
    let large = FIRST_LEG.map(|(x, y)| (2 * x, 2 * y));
    for points in [short, large] {
        check_release_packets(middle_engine([back]), &points, &[]);
    }
    for tail in [&[(5, 0)][..], &[(2, 0), (2, 1), (2, 3)]] {
        let mut points = FIRST_LEG.to_vec();
        points.extend_from_slice(tail);
        check_release_packets(middle_engine([back]), &points, &[]);
    }
}

#[test]
fn a_side_step_between_the_last_samples_still_counts_as_a_turn() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let tail = [(21, 11), (10, 13), (9, 9), (0, 11), (0, 0), (2, 0), (2, -3)];
    let curl = [
        (23, 9),
        (0, 9),
        (2, 5),
        (-2, 2),
        (0, 0),
        (3, 1),
        (3, -1),
        (2, -2),
    ];
    // 两个采样点之间先前进再反向，检查第一个中间点仍会漏掉回钩。
    let hidden = [
        (21, 11),
        (10, 13),
        (9, 9),
        (0, 11),
        (0, 0),
        (1, -2),
        (1, 2),
        (2, -3),
    ];
    for points in [&tail[..], &curl[..], &hidden[..]] {
        check_release_packets(middle_engine([back]), points, &[]);
    }
}
