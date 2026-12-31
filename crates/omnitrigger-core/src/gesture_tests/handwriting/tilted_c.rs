use super::*;

// 直径约 100 px 的圆弧，缺口 60°，倾斜 20°。纵向开口略小于半高，斜向仍超过一半。
const TILTED: [(i32, i32); 11] = [
    (98, 40),
    (87, 17),
    (66, 2),
    (40, 0),
    (17, 11),
    (2, 32),
    (0, 58),
    (11, 81),
    (32, 96),
    (58, 98),
    (81, 87),
];

#[test]
fn tilted_c_retries_in_both_directions_only_after_a_full_miss() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let copy = templates[0];
    let mut opposite_tilt = TILTED.map(|(x, y)| (x, 98 - y));
    opposite_tilt.reverse();
    for points in [TILTED, opposite_tilt] {
        let exact = GestureShape::from_polyline(&points).unwrap();
        assert!(copy.match_score(&exact) < GESTURE_ACCEPT);
        let retry = trace(&points).correction().unwrap();
        assert!(matches!(retry, GestureCorrection::TiltedArc(_)));
        assert!(retry.score(&copy) >= GESTURE_ACCEPT);
        check_release_packets(middle_engine(templates), &points, &[1]);
        check_release_packets(middle_engine([copy, exact]), &points, &[2]);
    }

    // 另一侧倾斜的画法原本就能匹配宽 C，不能多出复制候选。
    let wide = GestureShape::from_polyline(WIDE_COPY_WITH_TAIL).unwrap();
    assert!(wide.match_score(&drawn(&opposite_tilt)) >= GESTURE_ACCEPT);
    check_release_packets(middle_engine([copy, wide]), &opposite_tilt, &[2]);
    check_release_packets(middle_engine([wide, copy]), &opposite_tilt, &[1]);
}

#[test]
fn tilted_c_rejects_a_smaller_gap_reversal_mirror_and_extra_turn() {
    let copy = GestureShape::from_polyline(COPY).unwrap();
    // 仍倾斜 20°，但缺口缩小到 50°。
    let narrow_gap = [
        (99, 45),
        (89, 20),
        (68, 3),
        (42, 0),
        (17, 10),
        (2, 32),
        (0, 59),
        (12, 83),
        (34, 97),
        (61, 98),
        (84, 84),
    ];
    let mut reversed = TILTED;
    reversed.reverse();
    let mirrored = TILTED.map(|(x, y)| (-x, y));
    let mut retraced = TILTED.to_vec();
    retraced.insert(7, (20, 58));
    retraced.insert(8, (0, 58));
    for points in [&narrow_gap[..], &reversed, &mirrored, &retraced] {
        check_release_packets(middle_engine([copy]), points, &[]);
    }
}

#[test]
fn tilted_c_cannot_bypass_an_unavailable_specific_binding() {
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
    let mut unavailable = gesture(2, &TILTED);
    unavailable.process_scope.allow.push("chrome".into());
    let mut engine = Engine::new(vec![]).unwrap();
    engine
        .replace_with_fallback_policy(
            vec![gesture(1, COPY)],
            ExcludedApplications::default(),
            FallbackPolicy {
                unavailable: vec![unavailable],
                protected: [1].into(),
            },
        )
        .unwrap();
    engine.set_foreground_process(Some("chrome")).unwrap();
    check_release_packets(engine, &TILTED, &[]);
}
