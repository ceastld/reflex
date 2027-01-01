use super::*;

const LONG: [(i32, i32); 3] = [(97, -24), (0, 0), (-10, -39)];
const EQUAL: [(i32, i32); 3] = [(40, 11), (0, 0), (11, -40)];

fn packets(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    trace
}

#[test]
fn both_legs_can_lean_together_without_changing_template_scores() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let [copy, paste, back] = templates;
    for points in [LONG, EQUAL, [(97, -26), (0, 0), (-10, -39)]] {
        let trace = packets(&points);
        let full = trace.shape().unwrap();
        let original = back.match_score(&full);
        assert!(original < GESTURE_ACCEPT);
        assert!(!back.same_template(&full));
        let correction = trace.correction().expect("整体稍斜的直角应有复核结果");
        assert_eq!(correction.score(&back), GESTURE_ACCEPT);
        for other in [
            copy,
            paste,
            shape(&[Left]),
            shape(&[Up, Left]),
            shape(&[Left, Down]),
        ] {
            assert!(correction.score(&other) < GESTURE_ACCEPT);
        }
        assert_eq!(back.match_score(&full), original);
        assert_eq!(trace.shape(), Ok(full));
        check_release_packets(middle_engine(templates), &points, &[3]);
        check_release_packets(middle_engine([back, full]), &points, &[2]);
    }
}

#[test]
fn dense_reports_and_translations_preserve_the_rotated_corner() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let points: Vec<_> = (0..=97)
        .rev()
        .map(|x| (x, -(24 * x + 48) / 97))
        .chain((1..=39).map(|y| (-(10 * y + 19) / 39, -y)))
        .collect();
    let shifted: Vec<_> = points
        .iter()
        .map(|&(x, y)| (i32::MAX - 97 + x, i32::MIN + 39 + y))
        .collect();
    for path in [&points, &shifted] {
        check_release_packets(middle_engine([back]), path, &[1]);
    }
    // 同样是整体倾斜，转向的顺序和方向仍要与绑定一致。
    for path in [LONG.map(|(x, y)| (-x, y)), LONG.map(|(x, y)| (y, x))] {
        check_release_packets(middle_engine([back]), &path, &[]);
    }
}

#[test]
fn a_clipped_turn_must_not_invent_a_sloping_leg() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    // 原始转角是 (0, 0)，采样却会把它截在 (2, -1)。保留实际的上报间距，
    // 稀疏输入下同样的首尾可能已经直接命中。
    let vertical: Vec<_> = (0..=23)
        .rev()
        .map(|i| ((47 * i + 11) / 23, -(12 * i + 11) / 23))
        .chain((1..=8).map(|i| (0, -2 * i)))
        .collect();
    for points in [
        &vertical[..],
        &[(26, 9), (6, 2), (2, 1), (0, 0), (1, -2), (2, -6), (8, -21)],
    ] {
        assert!(packets(points).correction().is_none());
        check_release_packets(middle_engine([back]), points, &[]);
    }
    let sparse = [
        (47, -12),
        (6, -2),
        (2, -1),
        (0, 0),
        (0, -2),
        (0, -4),
        (0, -16),
    ];
    assert!(back.match_score(&packets(&sparse).shape().unwrap()) >= GESTURE_ACCEPT);
    check_release_packets(middle_engine([back]), &sparse, &[1]);
}

#[test]
fn a_tilted_corner_keeps_the_existing_action_and_scope_precedence() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let straight = shape(&[Left]);
    assert!(straight.match_score(&packets(&LONG).shape().unwrap()) >= GESTURE_ACCEPT);
    check_release_packets(middle_engine([back, straight]), &LONG, &[2]);
    check_release_packets(middle_engine([straight, back]), &LONG, &[1]);
    check_unavailable_corner(&LONG);
}

#[test]
fn skew_diagonals_curves_and_reversals_are_not_a_tilted_right_angle() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    for points in [
        &[(100, -29), (0, 0), (11, -39)][..],
        &[(100, 0), (0, 50), (0, 15)],
        &[(94, -34), (0, 0), (-14, -38)],
        &[(87, -50), (0, 0), (-20, -35)],
        &[(97, -24), (48, -18), (0, 0), (-10, -39)],
        &[(97, -24), (50, -12), (52, -12), (0, 0), (-10, -39)],
        &[(97, -24), (0, 0), (-5, -19), (-5, -18), (-10, -39)],
    ] {
        check_release_packets(middle_engine([back]), points, &[]);
    }
}
