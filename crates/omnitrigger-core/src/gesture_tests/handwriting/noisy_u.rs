use super::*;

#[test]
fn a_small_u_with_a_deeper_bottom_remains_distinct_from_paste() {
    // 半椭圆最低点从 21 偏到 24，逐点相似度已超过判重线。
    let points = [
        (0, 0),
        (1, 8),
        (3, 15),
        (6, 19),
        (9, 24),
        (12, 19),
        (15, 15),
        (17, 8),
        (18, 0),
    ];
    let v = GestureShape::from_polyline(PASTE).unwrap();
    let u = GestureShape::from_polyline(&points).unwrap();
    assert!(v.similarity(&u) >= GESTURE_DUPLICATE);
    assert_eq!(v.compare_stroke(&u), Err(GestureMismatch::TooRound));
    assert_eq!(u.compare_stroke(&v), Err(GestureMismatch::TooSharp));
    assert!(!v.same_template(&u) && !u.same_template(&v));
    check_release_packets(middle_engine([v]), &points, &[]);
    check_release_packets(middle_engine([u]), PASTE, &[]);
    check_release_packets(middle_engine([v, u]), &points, &[2]);
    check_release_packets(middle_engine([v, u]), PASTE, &[1]);
}

#[test]
fn small_jitter_cannot_turn_a_wide_bottom_into_paste() {
    let points = [
        (0, 0),
        (4, 4),
        (2, 13),
        (5, 17),
        (8, 19),
        (11, 17),
        (14, 13),
        (15, 7),
        (16, 0),
    ];
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    let retry = trace.correction().unwrap();
    assert!(matches!(retry, GestureCorrection::SmallJitter(_)));
    assert_eq!(retry.score(&paste), 0);
    check_release_packets(middle_engine([paste]), &points, &[]);
    check_release_packets(
        middle_engine([paste, trace.shape().unwrap()]),
        &points,
        &[2],
    );
}

#[test]
fn smoothing_can_preserve_a_narrow_v_or_corner_even_when_the_tip_moves() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    // 第一笔降噪后逐点相似度不到 80%，后两笔的尖端被平滑削短。
    let samples: [(&[(i32, i32)], usize); 3] = [
        (
            &[
                (-11, -6),
                (-5, -4),
                (-5, -6),
                (-6, -5),
                (-4, -2),
                (-4, 0),
                (0, 3),
                (-4, 4),
                (-2, 10),
                (2, 7),
                (2, 5),
                (6, 4),
                (3, 0),
                (8, -3),
                (5, -2),
                (8, -6),
                (8, -8),
            ],
            1,
        ),
        (
            &[
                (-9, -9),
                (-6, -7),
                (-5, -4),
                (-7, 1),
                (-2, -2),
                (-4, 2),
                (-5, 3),
                (0, 7),
                (2, 9),
                (4, 8),
                (2, 2),
                (6, 1),
                (8, -2),
                (6, -2),
                (8, -5),
                (6, -5),
                (9, -6),
            ],
            1,
        ),
        (
            &[
                (13, 3),
                (8, 5),
                (3, 3),
                (-1, 2),
                (1, 7),
                (-5, 5),
                (-5, 2),
                (-10, 6),
                (-10, 4),
                (-10, 2),
                (-7, -2),
                (-7, -7),
            ],
            2,
        ),
    ];
    for (points, index) in samples {
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        let (full, Some(retry @ GestureCorrection::Smoothed(_))) =
            trace.shape_with_correction().unwrap()
        else {
            panic!("应能复核连续抖动")
        };
        let saved = &templates[index];
        assert!(saved.match_score(&full) < GESTURE_ACCEPT);
        assert_eq!(retry.score(saved), GESTURE_ACCEPT);
        check_release_packets(middle_engine(templates), points, &[index as u64 + 1]);
        check_release_packets(middle_engine([*saved, full]), points, &[2]);
    }
}
