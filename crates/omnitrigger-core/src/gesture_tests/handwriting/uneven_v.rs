use super::*;

const HIGH_START: &[(i32, i32)] = &[(0, 0), (56, 60), (80, 21)];
const ROUNDED: &[(i32, i32)] = &[
    (0, 0),
    (48, 52),
    (54, 58),
    (60, 60),
    (66, 58),
    (72, 50),
    (80, 21),
];
const ROUNDED_MIRROR: &[(i32, i32)] = &[
    (0, 21),
    (8, 50),
    (14, 58),
    (20, 60),
    (26, 58),
    (32, 52),
    (80, 0),
];
const FLAT: &[(i32, i32)] = &[(0, 0), (48, 52), (54, 59), (66, 59), (72, 50), (80, 21)];
const SLOPING_BASE: &[(i32, i32)] = &[(0, 0), (55, 60), (70, 58), (80, 21)];

#[test]
fn uneven_v_retries_both_slopes_and_small_roundings_on_release() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let [copy, paste, back] = templates;
    for points in [
        HIGH_START,
        ROUNDED,
        ROUNDED_MIRROR,
        &[(0, 0), (48, 52), (60, 60), (72, 50), (80, 21)],
        &[(0, 24), (24, 60), (80, 0)],
        &[(0, 30), (15, 100), (100, 0)],
        &[(0, 0), (50, 55), (54, 58), (57, 59), (60, 56), (80, 22)],
    ] {
        // 保留实收坐标，最后一点来自松手包。整笔分数和模板判重不能被复核改写。
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        let (full, retry) = trace.shape_with_correction().unwrap();
        assert!(
            templates
                .iter()
                .all(|t| t.match_score(&full) < GESTURE_ACCEPT)
        );
        assert!(!paste.same_template(&full));
        let Some(retry @ GestureCorrection::UnevenTip(_)) = retry else {
            panic!("不等高 V 未复核 {points:?}");
        };
        assert!(retry.score(&paste) >= GESTURE_ACCEPT, "{points:?}");
        assert!(retry.score(&copy) < GESTURE_ACCEPT && retry.score(&back) < GESTURE_ACCEPT);
        check_release_packets(middle_engine(templates), points, &[2]);
        check_release_packets(middle_engine([copy, paste, back, full]), points, &[4]);
    }
}

#[test]
fn rounded_uneven_v_keeps_a_narrow_bottom_at_different_sample_intervals() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    for (points, expected) in [
        (ROUNDED, &[1][..]),
        (ROUNDED_MIRROR, &[1]),
        (FLAT, &[]),
        (SLOPING_BASE, &[]),
    ] {
        // 原始坐标以外，再用每 3 像素的试画采样和每 4 像素的输入事件复核。
        let (full, retry) = trace(points).shape_with_correction().unwrap();
        assert!(paste.match_score(&full) < GESTURE_ACCEPT);
        assert_eq!(
            retry.is_some_and(|r| r.score(&paste) >= GESTURE_ACCEPT),
            !expected.is_empty()
        );
        let mut engine = middle_engine([paste]);
        engine.pointer_moved(points[0], 0);
        assert!(input(&mut engine, InputKind::Down(MIDDLE), 0).consume);
        for pair in points.windows(2) {
            assert_eq!(
                stroke(&mut engine, pair[0], pair[1], 20),
                Decision::default()
            );
        }
        assert_eq!(
            input(&mut engine, InputKind::Up(MIDDLE), 40).triggered,
            expected
        );
    }
}

#[test]
fn uneven_v_does_not_add_a_choice_to_a_close_complete_hit() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let near = GestureShape::from_polyline(&[(0, 0), (32, 60), (80, 10)]).unwrap();
    let drawn = GestureShape::from_polyline(HIGH_START).unwrap();
    assert!(paste.match_score(&drawn) < GESTURE_ACCEPT);
    assert!(
        (GESTURE_ACCEPT..=GESTURE_ACCEPT + GESTURE_CLOSE_MARGIN)
            .contains(&near.match_score(&drawn))
    );
    check_release_packets(middle_engine([paste, near]), HIGH_START, &[2]);
    check_release_packets(middle_engine([near, paste]), HIGH_START, &[1]);
}

#[test]
fn uneven_v_excludes_bowls_extra_turns_reversals_vertical_legs_and_hooks() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    for points in [
        &[(0, 0), (5, 35), (30, 60), (68, 58), (80, 21)][..],
        FLAT,
        SLOPING_BASE,
        &[(0, 16), (6, 47), (12, 59), (24, 60), (30, 49), (80, 0)],
        &[
            (0, 0),
            (15, 42),
            (30, 55),
            (45, 60),
            (60, 57),
            (74, 43),
            (80, 21),
        ],
        &[
            (0, 0),
            (48, 52),
            (50, 45),
            (60, 60),
            (66, 58),
            (72, 50),
            (80, 21),
        ],
        &[
            (0, 0),
            (48, 52),
            (54, 58),
            (60, 60),
            (66, 58),
            (72, 50),
            (80, 21),
            (76, 27),
        ],
        &[(0, 0), (35, 40), (43, 29), (56, 60), (80, 21)],
        &[(0, 14), (12, 38), (9, 34), (17, 49), (64, 0)],
        &[(80, 21), (56, 60), (0, 0)],
        &[(0, 60), (56, 0), (80, 39)],
        &[(0, 30), (0, 60), (21, 100), (100, 0)],
        &[(0, 24), (0, 35), (21, 52), (66, 0)],
        &[(-1, 26), (1, 42), (12, 60), (47, 0)],
        &[(-1, 18), (1, 33), (10, 50), (35, -1)],
        &[(0, 0), (56, 60), (80, 48), (80, 21)],
        &[(0, 0), (56, 60), (80, 21), (76, 31)],
        &[(0, 0), (56, 60), (80, 21), (73, 25)],
    ] {
        check_release_packets(middle_engine([paste]), points, &[]);
    }
}
