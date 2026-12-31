use super::*;

const WOBBLE: [(i32, i32); 10] = [
    (24, 12),
    (21, 10),
    (18, 14),
    (15, 10),
    (12, 14),
    (9, 10),
    (6, 14),
    (3, 10),
    (0, 12),
    (0, 0),
];

#[test]
fn repeated_small_wobbles_retry_only_after_a_full_miss() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let back = templates[2];
    let wider = [
        (30, 15),
        (26, 12),
        (22, 18),
        (18, 12),
        (14, 18),
        (10, 12),
        (6, 18),
        (2, 12),
        (0, 15),
        (0, 0),
    ];
    for points in [WOBBLE, wider] {
        // 按原始鼠标包送入，避免插值改变相邻两次抖动的距离。
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        let full = trace.shape().unwrap();
        assert!(back.match_score(&full) < GESTURE_ACCEPT);
        assert!(matches!(
            trace.correction(),
            Some(GestureCorrection::Smoothed(_))
        ));
        check_release_packets(middle_engine(templates), &points, &[3]);
        check_release_packets(middle_engine([back, full]), &points, &[2]);
    }
}

#[test]
fn repeated_jitter_recovers_only_the_matching_letter_and_preserves_the_input() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let cases: [(&[(i32, i32)], u64); 2] = [
        (
            &[
                (6, -8),
                (3, -9),
                (1, -9),
                (-1, -6),
                (-5, -8),
                (-5, -8),
                (-9, -5),
                (-4, 1),
                (-6, 1),
                (-8, 1),
                (-6, 6),
                (-4, 9),
                (-3, 11),
                (-1, 12),
                (5, 8),
                (7, 12),
                (6, 11),
            ],
            1,
        ),
        (
            &[
                (0, 0),
                (2, 4),
                (6, 7),
                (3, 8),
                (3, 13),
                (7, 12),
                (6, 16),
                (10, 20),
                (14, 16),
                (9, 15),
                (12, 13),
                (14, 10),
                (15, 5),
                (15, 9),
                (21, 6),
                (18, -1),
                (20, 0),
            ],
            2,
        ),
    ];
    for (points, expected) in cases {
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        let original = trace.shape().unwrap();
        let (full, retry) = trace.shape_with_correction().unwrap();
        assert_eq!(full, original);
        let Some(GestureCorrection::Smoothed(filtered)) = retry else {
            panic!("连续抖动没有复核")
        };
        assert_ne!(filtered, original);
        assert!(
            templates
                .iter()
                .all(|t| t.match_score(&full) < GESTURE_ACCEPT)
        );
        check_release_packets(middle_engine(templates), points, &[expected]);
        check_release_packets(
            middle_engine([templates[0], templates[1], templates[2], full]),
            points,
            &[4],
        );
        let translated: Vec<_> = points
            .iter()
            .map(|&(x, y)| (i32::MAX - 32 + x, i32::MIN + 32 + y))
            .collect();
        check_release_packets(middle_engine(templates), &translated, &[expected]);
        let reversed: Vec<_> = points.iter().rev().copied().collect();
        check_release_packets(middle_engine(templates), &reversed, &[]);
    }
}

#[test]
fn smoothing_a_round_bottom_cannot_promote_it_to_a_sharp_v() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let points = [
        (-2, 1),
        (2, 2),
        (0, 5),
        (1, 7),
        (0, 8),
        (4, 12),
        (4, 14),
        (5, 17),
        (1, 16),
        (7, 18),
        (5, 18),
        (4, 22),
        (5, 22),
        (9, 22),
        (10, 22),
        (9, 19),
        (13, 18),
        (10, 21),
        (11, 19),
        (15, 17),
        (12, 15),
        (14, 13),
        (15, 11),
        (17, 9),
        (14, 7),
        (14, 1),
        (18, 2),
    ];
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    let Some(retry @ GestureCorrection::Smoothed(filtered)) = trace.correction() else {
        panic!("未进入连续抖动复核");
    };
    assert!(paste.similarity(&filtered) >= 800);
    assert_eq!(retry.score(&paste), 0);
    check_release_packets(middle_engine([paste]), &points, &[]);
}

#[test]
fn repeated_noise_does_not_erase_a_second_tip_a_bowl_or_a_sustained_fold() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let paths: [&[(i32, i32)]; 4] = [
        &[
            (0, 6),
            (2, 9),
            (4, 13),
            (6, 16),
            (8, 20),
            (10, 23),
            (11, 19),
            (14, 17),
            (17, 17),
            (19, 21),
            (21, 17),
            (25, 11),
            (27, 6),
            (31, 1),
        ],
        &[
            (-1, 2),
            (2, 2),
            (-1, 4),
            (-2, 6),
            (2, 7),
            (1, 10),
            (5, 16),
            (1, 17),
            (5, 17),
            (3, 17),
            (5, 20),
            (6, 22),
            (10, 24),
            (9, 20),
            (14, 23),
            (13, 21),
            (16, 21),
            (16, 18),
            (18, 21),
            (19, 19),
            (17, 14),
            (20, 14),
            (17, 9),
            (19, 10),
            (22, 3),
            (23, 0),
        ],
        &[
            (0, 12),
            (3, 15),
            (5, 18),
            (7, 22),
            (9, 25),
            (11, 28),
            (16, 33),
            (14, 30),
            (11, 30),
            (11, 27),
            (12, 30),
            (15, 34),
            (19, 38),
            (22, 41),
            (23, 37),
            (26, 34),
            (27, 31),
            (29, 27),
            (32, 23),
            (35, 19),
            (36, 15),
            (40, 9),
            (43, 5),
            (46, -1),
        ],
        &[(0, 0), (8, 16), (5, 16), (2, 16), (10, 20), (20, 0)],
    ];
    for points in paths {
        check_release_packets(middle_engine([paste]), points, &[]);
    }
}

#[test]
fn smoothing_cannot_bypass_a_restricted_full_stroke() {
    let gesture = |id, points: &[(i32, i32)]| {
        spec(
            id,
            &[],
            Activation::Gesture {
                button: MIDDLE,
                shape: GestureShape::from_polyline(points).unwrap(),
            },
        )
    };
    let mut unavailable = gesture(2, &WOBBLE);
    unavailable.process_scope.allow.push("chrome".into());
    for (process, expected) in [("chrome", &[][..]), ("editor", &[1][..])] {
        let mut engine = Engine::new(vec![]).unwrap();
        engine
            .replace_with_fallback_policy(
                vec![gesture(1, BACKSPACE)],
                ExcludedApplications::default(),
                FallbackPolicy {
                    unavailable: vec![unavailable.clone()],
                    protected: [1].into(),
                },
            )
            .unwrap();
        engine.set_foreground_process(Some(process)).unwrap();
        check_release_packets(engine, &WOBBLE, expected);
    }
}

#[test]
fn smoothing_preserves_minimum_length_and_deliberate_reversals() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    // 抖动让原包累计超过 32 px，实际只向左 18 px、向上 9 px。
    let short = [
        (18, 9),
        (15, 7),
        (12, 11),
        (9, 7),
        (6, 11),
        (3, 7),
        (0, 9),
        (0, 0),
    ];
    let mut trace = GestureTrace::new(short[0]);
    for &point in &short[1..] {
        trace.push(point);
    }
    assert!(trace.shape().is_ok());
    check_release_packets(middle_engine([back]), &short, &[]);

    // 仍有相同的上下波动，但中间沿原路向右折返了 5 px。
    let mut folded = WOBBLE.to_vec();
    folded.splice(4..4, [(20, 10), (15, 10)]);
    check_release_packets(middle_engine([back]), &folded, &[]);
}
