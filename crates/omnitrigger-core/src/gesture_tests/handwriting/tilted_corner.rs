use super::*;

const LONG: [(i32, i32); 3] = [(97, -24), (0, 0), (-10, -39)];
const EQUAL: [(i32, i32); 3] = [(40, 11), (0, 0), (11, -40)];
// 第一笔也像偏斜的尖角，第二笔也像两边不等长的尖角。
const OVERLAP: [[(i32, i32); 3]; 2] = [
    [(97, -31), (0, 0), (-12, -39)],
    [(90, -26), (0, 0), (-13, -40)],
];

fn packets(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    trace
}

#[test]
fn a_missed_tip_retries_the_corner_but_never_displaces_a_tip_match() {
    let [copy, paste, back] =
        [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let tip = paste.reversed();
    for points in OVERLAP {
        let trace = packets(&points);
        let (full, first) = trace.shape_with_correction().unwrap();
        let first = first.unwrap();
        assert_eq!(first.score(&tip), GESTURE_ACCEPT);
        assert_eq!(first.score(&back), 0);
        let (original, mut retries) = trace.shape_with_retries().unwrap();
        assert_eq!(original, full);
        assert_eq!(retries.next(), Some(first));
        let corner = retries.next().unwrap();
        assert!(matches!(corner, GestureCorrection::TiltedCorner { .. }));
        assert_eq!(corner.score(&back), GESTURE_ACCEPT);
        assert_eq!(corner.score(&tip), 0);
        assert_eq!(retries.next(), None);
        assert!(
            back.match_score(&full) < GESTURE_ACCEPT && tip.match_score(&full) < GESTURE_ACCEPT
        );
        check_release_packets(middle_engine([back, tip]), &points, &[2]);
        check_release_packets(middle_engine([tip, back]), &points, &[1]);
        check_release_packets(middle_engine([back, tip, full]), &points, &[3]);
        check_release_packets(middle_engine([copy, paste, back]), &points, &[3]);
        check_unavailable_corner(&points);
    }
}

#[test]
fn neither_a_choice_nor_a_blocked_tip_may_fall_through_to_backspace() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let tip = GestureShape::from_polyline(PASTE).unwrap().reversed();
    let tall = GestureShape::from_polyline(&[(100, 0), (50, 140), (0, 0)]).unwrap();
    let gesture = |id, shape| {
        spec(
            id,
            &[],
            Activation::Gesture {
                button: MIDDLE,
                shape,
            },
        )
    };
    let mut unavailable = gesture(3, tip);
    unavailable.process_scope.allow.push("chrome".into());
    let mut protected = Engine::new(vec![]).unwrap();
    protected
        .replace_with_fallback_policy(
            vec![gesture(1, back), gesture(2, tip)],
            ExcludedApplications::default(),
            FallbackPolicy {
                unavailable: vec![unavailable],
                protected: [2].into(),
            },
        )
        .unwrap();
    protected.set_foreground_process(Some("chrome")).unwrap();
    for points in OVERLAP {
        let mut choice = middle_engine([back, tip, tall]);
        for engine in [&mut choice, &mut protected] {
            engine.pointer_moved(points[0], 0);
            assert!(input(engine, InputKind::Down(MIDDLE), 1).consume);
            for &p in &points[1..] {
                assert_eq!(engine.pointer_moved(p, 10), Decision::default());
            }
            let up = input(engine, InputKind::Up(MIDDLE), 15);
            assert!(up.consume && up.triggered.is_empty() && up.replay.is_empty());
            assert!(engine.take_gesture_miss().is_none());
        }
        let candidates = choice.take_gesture_choice().unwrap();
        assert_eq!(
            candidates.candidates().collect::<Vec<_>>(),
            [(2, GESTURE_ACCEPT), (3, GESTURE_ACCEPT)]
        );
        assert!(protected.take_gesture_choice().is_none());
    }
}

#[test]
fn an_unavailable_tip_guards_only_the_protected_corner_in_its_scope() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let tip = GestureShape::from_polyline(PASTE).unwrap().reversed();
    let gesture = |id, shape| {
        spec(
            id,
            &[],
            Activation::Gesture {
                button: MIDDLE,
                shape,
            },
        )
    };
    let mut unavailable = gesture(2, tip);
    unavailable.process_scope.allow.push("chrome".into());
    for points in OVERLAP {
        for (process, protected, expected) in [
            ("chrome", true, &[][..]),
            ("editor", true, &[1][..]),
            ("chrome", false, &[1][..]),
        ] {
            let mut engine = Engine::new(vec![]).unwrap();
            engine
                .replace_with_fallback_policy(
                    vec![gesture(1, back)],
                    ExcludedApplications::default(),
                    FallbackPolicy {
                        unavailable: vec![unavailable.clone()],
                        protected: if protected {
                            [1].into()
                        } else {
                            Default::default()
                        },
                    },
                )
                .unwrap();
            engine.set_foreground_process(Some(process)).unwrap();
            check_release_packets(engine, &points, expected);
        }
    }
}

#[test]
fn a_wide_reversed_v_with_nearly_level_ends_stays_a_tip() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let tip = GestureShape::from_polyline(PASTE).unwrap().reversed();
    for points in [
        [(60, 2), (6, 20), (0, 0)],
        [(96, 4), (9, 32), (0, 0)],
        [(144, 6), (14, 48), (0, 0)],
    ] {
        let trace = packets(&points);
        assert!(matches!(
            trace.correction(),
            Some(GestureCorrection::OffCenter(_))
        ));
        check_release_packets(middle_engine([back]), &points, &[]);
        check_release_packets(middle_engine([back, tip]), &points, &[2]);
    }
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
