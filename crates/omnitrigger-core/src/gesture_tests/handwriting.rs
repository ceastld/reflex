use super::*;

mod corner_jitter;
mod corner_release;
mod dense_corner;
mod hooked_tail;
mod inner_turn;
mod jitter;
mod noisy_u;
mod press_drift;
mod release_steps;
mod rounded_corner;
mod short_arc;
mod short_turn;
mod tilted_c;
mod tilted_corner;
mod uneven_v;

const COPY: &[(i32, i32)] = &[
    (70, 8),
    (48, 0),
    (20, 6),
    (4, 27),
    (0, 50),
    (5, 77),
    (22, 95),
    (50, 100),
    (70, 92),
];
const PASTE: &[(i32, i32)] = &[(0, 0), (50, 100), (100, 0)];
const BACKSPACE: &[(i32, i32)] = &[(200, 100), (0, 100), (0, 0)];

// 宽 120 的 C 松手前往右上方多画一小段。
const WIDE_COPY_WITH_TAIL: &[(i32, i32)] = &[
    (120, 10),
    (80, 0),
    (30, 8),
    (3, 27),
    (0, 53),
    (5, 80),
    (40, 96),
    (80, 100),
    (120, 90),
    (135, 72),
];

fn middle_engine<const N: usize>(templates: [GestureShape; N]) -> Engine {
    let bindings = (1..).zip(templates).map(|(id, shape)| {
        let activation = Activation::Gesture {
            button: MIDDLE,
            shape,
        };
        spec(id, &[], activation)
    });
    Engine::new(bindings.collect()).unwrap()
}

// 用两种采样间距核对形状得分和引擎分派。三个手势共享中键，松开时只能命中预期项。
fn check(points: &[(i32, i32)], expected: &[u64]) {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    check_with_templates(templates, points, expected);
}

fn check_with_templates(templates: [GestureShape; 3], points: &[(i32, i32)], expected: &[u64]) {
    let sample = drawn(points);
    let scores = templates.map(|template| template.match_score(&sample));
    if let [id] = expected {
        assert!(
            scores[*id as usize - 1] >= GESTURE_ACCEPT,
            "{points:?} {scores:?}"
        );
    } else {
        assert!(
            scores.iter().all(|&s| s < GESTURE_ACCEPT),
            "{points:?} {scores:?}"
        );
    }
    let mut engine = middle_engine(templates);
    engine.pointer_moved(points[0], 0);
    assert!(input(&mut engine, InputKind::Down(MIDDLE), 0).consume);
    for (i, pair) in points.windows(2).enumerate() {
        assert_eq!(
            stroke(&mut engine, pair[0], pair[1], (i as u64 + 1) * 20),
            Decision::default()
        );
    }
    let up = input(&mut engine, InputKind::Up(MIDDLE), 300);
    assert!(up.consume && up.replay.is_empty());
    assert_eq!(up.triggered, expected, "{points:?} {scores:?}");
    assert_eq!(engine.take_gesture_choice(), None);
}

#[test]
fn compact_c_triggers_once_on_release_inside_the_start_radius() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let mut engine = middle_engine(templates);
    let up = compact_release(&mut engine, COMPACT_C, 70);
    assert!(up.consume && up.replay.is_empty());
    assert_eq!(up.triggered, [1]);

    // 截止前一刻仍可命中，前缀的按下和释放也不能漏给应用。
    let activation = Activation::Gesture {
        button: MIDDLE,
        shape: templates[0],
    };
    let mut engine = Engine::new(vec![spec(1, &[CAPS], activation)]).unwrap();
    let down = input(&mut engine, InputKind::Down(CAPS), 0);
    assert!(down.consume && down.replay.is_empty());
    let deadline = u64::from(GESTURE_START_MS);
    let up = compact_release(&mut engine, COMPACT_C, deadline - 1);
    assert!(up.consume && up.replay.is_empty());
    assert_eq!(up.triggered, [1]);
    let caps = input(&mut engine, InputKind::Up(CAPS), deadline + 1);
    assert!(caps.consume && caps.replay.is_empty() && caps.triggered.is_empty());
}

#[test]
fn compact_c_does_not_claim_a_click_on_a_tie_or_a_blocked_action() {
    let [copy, wide, paste] =
        [COPY, WIDE_COPY_WITH_TAIL, PASTE].map(|p| GestureShape::from_polyline(p).unwrap());
    let sample = GestureShape::from_polyline(COMPACT_C).unwrap();
    assert!(copy.matches_compact_arc(&sample));
    assert!(wide.match_score(&sample) >= GESTURE_ACCEPT);
    assert!(!wide.matches_compact_arc(&sample));
    assert!(
        copy.match_score(&sample)
            .abs_diff(wide.match_score(&sample))
            <= GESTURE_CLOSE_MARGIN
    );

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
    let guarded = |shape, process| {
        let mut unavailable = gesture(3, shape);
        unavailable.process_scope.allow.push("Chrome.EXE".into());
        let mut engine = Engine::new(vec![]).unwrap();
        engine
            .replace_with_fallback_policy(
                vec![gesture(1, copy), gesture(2, paste)],
                ExcludedApplications::default(),
                FallbackPolicy {
                    unavailable: vec![unavailable],
                    protected: [1].into(),
                },
            )
            .unwrap();
        engine.set_foreground_process(Some(process)).unwrap();
        engine
    };
    assert!(!copy.same_template(&sample));
    for mut engine in [
        middle_engine([copy, wide]),
        middle_engine([wide]),
        guarded(copy, "chrome"),
        guarded(sample, "chrome"),
    ] {
        let up = compact_release(&mut engine, COMPACT_C, 70);
        assert!(up.consume && up.triggered.is_empty());
        assert_eq!(up.replay, [InputKind::Down(MIDDLE), InputKind::Up(MIDDLE)]);
    }
    let up = compact_release(&mut guarded(sample, "editor"), COMPACT_C, 70);
    assert!(up.consume && up.replay.is_empty());
    assert_eq!(up.triggered, [1]);
}

#[test]
fn compact_motion_preserves_click_replay_on_a_miss_jitter_or_timeout() {
    let [copy, paste, back] =
        [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let jitter = &[(0, 0), (8, 0), (0, 0), (8, 0), (0, 0)];
    for (mut engine, points) in [
        (middle_engine([paste, back]), COMPACT_C),
        (middle_engine([copy, paste, back]), jitter),
    ] {
        let up = compact_release(&mut engine, points, 70);
        assert!(up.consume && up.triggered.is_empty());
        assert_eq!(up.replay, [InputKind::Down(MIDDLE), InputKind::Up(MIDDLE)]);
    }

    // 恰好到期，先回放按下，再放行真实抬起。
    let mut engine = middle_engine([copy]);
    let up = compact_release(&mut engine, COMPACT_C, u64::from(GESTURE_START_MS));
    assert!(!up.consume && up.triggered.is_empty());
    assert_eq!(up.replay, [InputKind::Down(MIDDLE)]);
}

// 折线长约 32.8 px，离起点最远约 11.2 px。按原始包送入，不补插值。
const COMPACT_C: &[(i32, i32)] = &[
    (10, 4),
    (7, 0),
    (3, 0),
    (0, 4),
    (0, 9),
    (4, 13),
    (9, 13),
    (12, 12),
];

fn compact_release(engine: &mut Engine, points: &[(i32, i32)], at: u64) -> Decision {
    let mut trace = GestureTrace::new(points[0]);
    engine.pointer_moved(points[0], 0);
    let down = input(engine, InputKind::Down(MIDDLE), 0);
    assert!(down.consume && down.triggered.is_empty() && down.replay.is_empty());
    for (i, &point) in points.iter().enumerate().skip(1) {
        trace.push(point);
        assert_eq!(
            engine.pointer_moved(point, i as u64 * 10),
            Decision::default()
        );
    }
    assert!(!trace.started() && trace.shape().is_ok());
    assert_eq!(engine.gesture_session(), Some((MIDDLE, false)));
    let up = input(engine, InputKind::Up(MIDDLE), at);
    assert_eq!(engine.gesture_session(), None);
    assert_eq!(engine.take_gesture_choice(), None);
    assert_eq!(
        input(engine, InputKind::Up(MIDDLE), at + 1),
        Decision::default()
    );
    up
}

#[test]
fn short_corner_survives_dense_and_sparse_packets_without_lowering_minimum_length() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    // 直接送入原始点，不补插值。拐点距离上一个采样点仅 2 px，最后一点来自松手。
    let dense: Vec<_> = (0..23)
        .rev()
        .map(|x| (x, 10))
        .chain((0..10).rev().map(|y| (0, y)))
        .collect();
    let sparse = [(2, 10), (0, 10), (0, 0)];
    for (width, packets) in [
        (23, dense.as_slice()),
        (23, &sparse[..]),
        (22, &sparse[..]),
        (21, &sparse[..]),
    ] {
        let start = (width, 10);
        let mut trace = GestureTrace::new(start);
        let mut engine = middle_engine(templates);
        engine.pointer_moved(start, 0);
        let down = input(&mut engine, InputKind::Down(MIDDLE), 1);
        assert!(down.consume && down.triggered.is_empty() && down.replay.is_empty());
        for (i, &point) in packets.iter().enumerate() {
            trace.push(point);
            assert_eq!(
                engine.pointer_moved(point, i as u64 + 2),
                Decision::default()
            );
        }
        let up = input(&mut engine, InputKind::Up(MIDDLE), packets.len() as u64 + 1);
        assert!(up.consume && up.replay.is_empty());
        if width >= 22 {
            let full = GestureShape::from_polyline(&[start, (0, 10), (0, 0)]).unwrap();
            assert!(full.similarity(&trace.shape().unwrap()) >= 999);
            assert!(templates[2].match_score(&full) >= GESTURE_ACCEPT);
            assert_eq!(up.triggered, [3]);
        } else {
            assert_eq!(trace.shape(), Err(GestureShapeError::TooShort));
            assert!(up.triggered.is_empty());
        }
        assert_eq!(engine.take_gesture_choice(), None);
        assert_eq!(
            input(&mut engine, InputKind::Up(MIDDLE), 50),
            Decision::default()
        );
    }
}

#[test]
fn tiny_v_keeps_its_tip_across_rounded_mouse_packets() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    // 前两段方向相同，仅有整像素取整误差。漏掉 (8, 15) 后，34 px 会变成 30.58 px。
    for (before, tip, end) in [
        ((7, 13), (8, 15), (16, 0)),
        ((7, 13), (8, 15), (15, 0)),
        ((7, 13), (8, 14), (16, 0)),
        ((5, 14), (6, 16), (12, 0)),
    ] {
        let expected = GestureShape::from_polyline(&[(0, 0), tip, end]).unwrap();
        let returning = (tip.0, tip.1 - 1);
        for packets in [
            &[tip, end][..],
            &[before, tip, end][..],
            &[before, tip, returning, end][..],
        ] {
            let mut trace = GestureTrace::new((0, 0));
            let mut engine = middle_engine(templates);
            engine.pointer_moved((0, 0), 0);
            let down = input(&mut engine, InputKind::Down(MIDDLE), 1);
            assert!(down.consume && down.triggered.is_empty() && down.replay.is_empty());
            for (i, &point) in packets.iter().enumerate() {
                trace.push(point);
                assert_eq!(
                    engine.pointer_moved(point, i as u64 + 2),
                    Decision::default()
                );
            }
            assert_eq!(trace.shape(), Ok(expected), "{packets:?}");
            let up = input(&mut engine, InputKind::Up(MIDDLE), 10);
            assert!(up.consume && up.replay.is_empty());
            assert_eq!(up.triggered, [2]);
            assert_eq!(engine.take_gesture_choice(), None);
            assert_eq!(
                input(&mut engine, InputKind::Up(MIDDLE), 11),
                Decision::default()
            );
        }
    }
}

#[test]
fn tiny_v_survives_rounding_across_two_short_steps_before_the_tip() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let recorded = |points: &[(i32, i32)]| {
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        trace.shape()
    };
    // 实际走过 32 px，漏掉 (8, 14) 后只剩约 29 px。
    for points in [
        &[(0, 0), (5, 9), (6, 12), (8, 14), (16, 0)][..],
        &[(0, 0), (5, 9), (6, 12), (7, 13), (8, 14), (16, 0)],
        &[(0, 0), (5, 9), (6, 12), (8, 13), (8, 14), (16, 0)],
        &[(0, 0), (5, 9), (6, 12), (8, 14), (16, 0), (16, 0)],
        &[(0, 0), (5, 9), (6, 12), (8, 14), (10, 10), (13, 5), (16, 0)],
    ] {
        assert!(recorded(points).is_ok(), "{points:?}");
        check_release_packets(middle_engine(templates), points, &[2]);
    }

    // 原采样已足长时保持原形状。真正短的笔画和往返抖动仍不能凑足长度。
    let original = recorded(&[(0, 0), (5, 9), (6, 12), (21, 0)]).unwrap();
    let long = [(0, 0), (5, 9), (6, 12), (8, 14), (21, 0)];
    assert_eq!(recorded(&long), Ok(original));
    let short = [(0, 0), (5, 9), (6, 12), (8, 14), (14, 0)];
    let jitter = |p| [(0, 0), (5, 9), (6, 12), (8, 14), p, (8, 14), p, (16, 0)];
    let steep = [(0, 0), (1, 6), (1, 10), (1, 13), (2, 15), (13, 0)];
    let marginal = [(0, 0), (1, 3), (1, 7), (3, 10), (3, 12), (20, 2)];
    let slanted = [(20, 2), (14, 5), (9, 7), (3, 11), (1, 11), (0, 0)];
    for points in [
        &short[..],
        &jitter((6, 12)),
        &jitter((5, 11)),
        &steep,
        &marginal,
        &slanted,
    ] {
        assert_eq!(recorded(points), Err(GestureShapeError::TooShort));
        check_release_packets(middle_engine(templates), points, &[]);
    }
}

#[test]
fn tip_recovery_ignores_short_strokes_jitter_and_already_long_enough_shapes() {
    let mut trace = GestureTrace::new((0, 0));
    for point in [(7, 11), (8, 13), (16, 0)] {
        trace.push(point);
    }
    assert_eq!(trace.shape(), Err(GestureShapeError::TooShort));

    let mut trace = GestureTrace::new((0, 0));
    trace.push((7, 13));
    for _ in 0..50 {
        trace.push((8, 15));
        trace.push((7, 13));
    }
    trace.push((16, 0));
    assert_eq!(trace.shape(), Err(GestureShapeError::TooShort));

    let mut trace = GestureTrace::new((0, 0));
    for point in [(7, 13), (8, 15), (21, 0)] {
        trace.push(point);
    }
    let original = GestureShape::from_polyline(&[(0, 0), (7, 13), (21, 0)]);
    assert_eq!(trace.shape(), original);
}

#[test]
fn tiny_reversals_do_not_accumulate_extra_distance_at_a_corner() {
    let mut trace = GestureTrace::new((21, 10));
    trace.push((0, 10));
    for _ in 0..50 {
        trace.push((-2, 10));
        trace.push((0, 10));
    }
    trace.push((0, 0));
    assert_eq!(trace.shape(), Err(GestureShapeError::TooShort));
}

#[test]
fn narrow_and_wide_letters_and_left_then_up_dispatch_on_release() {
    for width in [50, 80, 120] {
        check(
            &[
                (width, 10),
                (width * 2 / 3, 0),
                (width / 4, 8),
                (3, 27),
                (0, 53),
                (5, 80),
                (width / 3, 96),
                (width * 2 / 3, 100),
                (width, 90),
            ],
            &[1],
        );
    }
    for width in [60, 100, 160] {
        check(&[(0, 0), (width / 2, 100), (width, 0)], &[2]);
    }
    for width in [100, 200, 400] {
        check(&[(width, 100), (0, 100), (0, 0)], &[3]);
    }
}

#[test]
fn off_center_v_matches_paste_but_yields_to_its_own_binding() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let [copy, paste, _] = templates;
    for (x, y) in [(10, 0), (10, 10), (90, 0), (90, 10)] {
        let points = [(0, 0), (x, 100), (100, y)];
        let exact = GestureShape::from_polyline(&points).unwrap();
        assert!(paste.similarity(&exact) < GESTURE_ACCEPT);
        assert!(paste.match_score(&exact) < GESTURE_ACCEPT);
        let correction = trace(&points).correction().unwrap();
        assert!(matches!(correction, GestureCorrection::OffCenter(_)));
        assert_eq!(correction.score(&paste), GESTURE_ACCEPT, "{points:?}");
        assert_eq!(
            trace(PASTE).correction().unwrap().score(&exact),
            GESTURE_ACCEPT
        );
        assert!(!paste.same_template(&exact) && !exact.same_template(&paste));
        check_release_packets(middle_engine(templates), &points, &[2]);

        let both = [copy, paste, exact];
        check_with_templates(both, &points, &[3]);
        check_with_templates(both, PASTE, &[2]);
    }
}

#[test]
fn off_center_v_does_not_add_a_choice_to_an_existing_match() {
    let points = [(0, 0), (10, 100), (100, 0)];
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let near = GestureShape::from_polyline(&[(0, 0), (38, 100), (100, 0)]).unwrap();
    let sample = GestureShape::from_polyline(&points).unwrap();
    assert!(near.match_score(&sample) >= GESTURE_ACCEPT);
    assert!(paste.match_score(&sample) < GESTURE_ACCEPT);
    check_release_packets(middle_engine([paste, near]), &points, &[2]);
    check_release_packets(middle_engine([near, paste]), &points, &[1]);
}

#[test]
fn off_center_v_tolerance_excludes_vertical_legs_extra_turns_and_hooks() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let reject = |points: &[(i32, i32)]| {
        let exact = GestureShape::from_polyline(points).unwrap();
        let score = paste.match_score(&exact);
        assert_eq!(score, exact.match_score(&paste));
        assert!(score < GESTURE_ACCEPT, "{points:?} {score}");
        check(points, &[]);
        check_release_packets(middle_engine([paste]), points, &[]);
    };
    for x in [0, 4, 96, 100] {
        reject(&[(0, 0), (x, 100), (100, 0)]);
    }
    reject(&[(-1, 0), (3, 80), (52, -5)]);
    reject(&[(100, 0), (10, 100), (0, 0)]);
    reject(&[(0, 100), (10, 0), (100, 100)]);
    // 尖点已经离开边缘，起笔或收笔仍有一段直立。
    reject(&[(0, 0), (0, 40), (10, 100), (100, 0)]);
    reject(&[(0, 0), (90, 100), (100, 40), (100, 0)]);
    // 这些轨迹也有明显的主尖角，但中途折返或末端向下、向左回钩。
    reject(&[(0, 0), (12, 100), (20, 75), (25, 90), (100, 0)]);
    reject(&[(0, 0), (10, 100), (100, 0), (95, 10)]);
    reject(&[(0, 0), (10, 100), (100, 0), (90, 5)]);
}

#[test]
fn slight_wobbles_at_both_ends_keep_the_intended_action() {
    let mut copy = COPY.to_vec();
    copy.insert(0, (68, 7));
    copy.push((68, 94));
    check(&copy, &[1]);
    check(&[(2, 2), (0, 0), (48, 100), (100, 0), (99, 3)], &[2]);
    check(
        &[(198, 99), (200, 100), (4, 99), (0, 94), (1, 0), (3, 2)],
        &[3],
    );
}

#[test]
fn lifted_copy_and_slanted_left_then_up_yield_to_exact_bindings() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    for (original, points, id) in [
        (COPY, WIDE_COPY_WITH_TAIL, 1),
        (BACKSPACE, &[(100, 17), (0, 25), (0, 0)][..], 3),
        (BACKSPACE, &[(100, 12), (0, 25), (0, 0)][..], 3),
    ] {
        check(points, &[id]);
        let template = GestureShape::from_polyline(original).unwrap();
        let exact = GestureShape::from_polyline(points).unwrap();
        assert!(template.similarity(&exact) < GESTURE_ACCEPT);
        let adjusted = template.match_score(&exact);
        assert_eq!(adjusted, exact.match_score(&template));
        assert!(adjusted >= GESTURE_ACCEPT);
        assert!(adjusted + GESTURE_CLOSE_MARGIN < GESTURE_DUPLICATE);

        // 单独注册这种画法后，应直接触发新绑定，不能弹出二选一。
        check_with_templates([template, exact, paste], points, &[2]);
    }
}

#[test]
fn reversed_or_nearly_closed_copy_and_extra_turn_stay_unmatched() {
    let mut reversed = WIDE_COPY_WITH_TAIL.to_vec();
    reversed.reverse();
    check(&reversed, &[]);
    check(
        &[
            (120, 5),
            (50, 0),
            (10, 20),
            (0, 50),
            (10, 80),
            (45, 100),
            (100, 100),
            (130, 80),
            (135, 20),
        ],
        &[],
    );
    check(&[(100, 12), (0, 25), (0, 0), (20, 0)], &[]);
}

#[test]
fn closed_circles_and_nearly_closed_ellipses_are_independent_of_copy() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    // 窄椭圆在右上方留一个小缺口。宽椭圆从 (90, 20) 画到 (98, 36) 再横向拉伸。
    let mut narrow = CIRCLE;
    narrow[0] = (98, 36);
    let narrow = narrow.map(|(x, y)| ((x * 7 + 5) / 10, y));
    let mut tilted = CIRCLE[1..].to_vec();
    tilted.push((98, 36));
    for (x, _) in &mut tilted {
        *x = *x * 3 / 2;
    }
    for (open, similar_oval) in [(COPY, &narrow[..]), (WIDE_COPY_WITH_TAIL, &tilted[..])] {
        let copy = GestureShape::from_polyline(open).unwrap();
        let near = GestureShape::from_polyline(similar_oval).unwrap();
        assert!(copy.similarity(&near) >= GESTURE_ACCEPT);
        assert_eq!(
            copy.compare_stroke(&near),
            Err(GestureMismatch::GapTooSmall)
        );
        assert_eq!(
            near.compare_stroke(&copy),
            Err(GestureMismatch::GapTooLarge)
        );
        for points in [&CIRCLE[..], &narrow[..], &tilted[..]] {
            let closed = GestureShape::from_polyline(points).unwrap();
            assert!(copy.match_score(&closed) < GESTURE_ACCEPT);
            assert_eq!(copy.match_score(&closed), closed.match_score(&copy));
            assert!(!copy.same_template(&closed) && !closed.same_template(&copy));
            check_with_templates([copy, paste, back], points, &[]);
            for (both, copy_id, circle_id) in
                [([copy, closed, paste], 1, 2), ([closed, copy, paste], 2, 1)]
            {
                check_with_templates(both, open, &[copy_id]);
                check_with_templates(both, points, &[circle_id]);
            }
        }
    }
}

// 圆心 (50, 50)，半径 50。从最右侧起笔，经上、左、下回到起点。
const CIRCLE: [(i32, i32); 15] = [
    (100, 50),
    (90, 20),
    (80, 10),
    (50, 0),
    (20, 10),
    (10, 20),
    (2, 36),
    (0, 50),
    (2, 64),
    (10, 80),
    (20, 90),
    (50, 100),
    (80, 90),
    (90, 80),
    (100, 50),
];

#[test]
fn a_small_loop_cannot_be_reopened_by_trimming_the_end_of_the_stroke() {
    let copy = GestureShape::from_polyline(WIDE_COPY_WITH_TAIL).unwrap();
    let points = [(24, 8), (23, 5), (8, 1), (2, 12), (22, 15), (24, 11)];
    let mut trace = GestureTrace::new(points[0]);
    for &p in &points[1..] {
        trace.push(p);
    }
    let full = trace.shape().unwrap();
    assert_eq!(
        copy.compare_stroke(&full),
        Err(GestureMismatch::GapTooSmall)
    );
    let trimmed = GestureShape::from_polyline(&points[..points.len() - 1]).unwrap();
    assert!(copy.release_score(&trimmed) >= GESTURE_ACCEPT);
    assert_eq!(trace.release_variant(), None);
    assert_eq!(trace.correction(), None);
    check_release_packets(middle_engine([copy]), &points, &[]);
    check_release_packets(middle_engine([copy, full]), &points, &[2]);
}

#[test]
fn open_circular_arc_matches_copy_even_when_the_template_spans_the_full_height() {
    let template = &[(75, 0), (20, 0), (0, 30), (0, 70), (20, 100), (75, 100)];
    let copy = GestureShape::from_polyline(template).unwrap();
    // 同一圆弧保留高度六成的开口。旧的首尾折返判断会拒绝这条本已达标的轨迹。
    let open = &CIRCLE[1..CIRCLE.len() - 1];
    let arc = GestureShape::from_polyline(open).unwrap();
    let direct = copy.similarity(&arc);
    assert!((GESTURE_ACCEPT..GESTURE_DUPLICATE - GESTURE_CLOSE_MARGIN - 1).contains(&direct));
    assert!(copy.match_score(&arc) >= GESTURE_ACCEPT);
    assert_eq!(copy.match_score(&arc), arc.match_score(&copy));
    let [paste, back] = [PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    check_with_templates([copy, paste, back], open, &[1]);

    // 画得更宽时需要宽高补偿。补偿不能把倒画、另存的宽弧线派给原操作。
    let wide: Vec<_> = open.iter().map(|&(x, y)| (2 * x, y)).collect();
    let exact = GestureShape::from_polyline(&wide).unwrap();
    assert!(copy.similarity(&exact) < GESTURE_ACCEPT);
    let score = copy.match_score(&exact);
    assert!((GESTURE_ACCEPT..=GESTURE_ACCEPT + GESTURE_CLOSE_MARGIN / 2).contains(&score));
    assert_eq!(exact.match_score(&copy), score);
    assert!(copy.match_score(&exact.reversed()) < GESTURE_ACCEPT);
    check_with_templates([copy, paste, back], &wide, &[1]);
    check_with_templates([copy, exact, back], &wide, &[2]);
}

#[test]
fn sparse_c_with_offset_endpoints_retries_only_after_a_full_miss() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let copy = templates[0];
    for points in [
        [(50, 0), (0, 35), (25, 85), (100, 100)],
        [(90, 0), (15, 20), (0, 65), (40, 100)],
        [(13, 0), (0, 9), (5, 20), (25, 25)],
    ] {
        // 快速划过时只收到两个移动坐标，最后一点由松手包提供。
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        let full = trace.shape().unwrap();
        assert!(copy.match_score(&full) < GESTURE_ACCEPT, "{points:?}");
        assert!(
            trace.correction().unwrap().score(&copy) >= GESTURE_ACCEPT,
            "{points:?}"
        );
        check_release_packets(middle_engine(templates), &points, &[1]);
        check_release_packets(middle_engine([copy, full]), &points, &[2]);

        let mut reversed = points;
        reversed.reverse();
        check_release_packets(middle_engine([copy]), &reversed, &[]);
        let mirrored = points.map(|(x, y)| (-x, y));
        check_release_packets(middle_engine([copy]), &mirrored, &[]);
    }
}

#[test]
fn arc_alignment_preserves_hooks_and_long_flat_edges() {
    let copy = GestureShape::from_polyline(COPY).unwrap();
    for points in [
        &[(46, 0), (3, 41), (26, 106), (104, 145), (113, 125)][..],
        &[(12, 1), (0, 15), (5, 39), (31, 54), (35, 49)],
        &[(12, 0), (0, 20), (7, 50), (39, 58), (37, 58)],
        &[(23, -2), (0, 14), (3, 85), (58, 95)],
    ] {
        check_release_packets(middle_engine([copy]), points, &[]);
    }
}

#[test]
fn sparse_c_retry_excludes_a_blunt_angle_and_a_nearly_closed_loop() {
    let copy = GestureShape::from_polyline(COPY).unwrap();
    for points in [
        &[(70, 0), (0, 46), (0, 54), (70, 100)][..],
        &[(90, 35), (50, 0), (0, 30), (0, 70), (50, 100), (90, 65)],
    ] {
        let full = GestureShape::from_polyline(points).unwrap();
        assert!(copy.similarity(&full) >= GESTURE_ACCEPT);
        assert!(copy.match_score(&full) < GESTURE_ACCEPT);
        check_release_packets(middle_engine([copy]), points, &[]);
    }
}

#[test]
fn a_similar_chord_does_not_hide_a_steep_first_leg_or_a_rounded_bottom() {
    // 这两笔到首尾连线的相对距离也接近折线，仍须区分起笔方向和尖角。
    check(&[(100, 0), (0, 50), (0, 15)], &[]);
    check(
        &[
            (0, 0),
            (8, 35),
            (28, 90),
            (80, 100),
            (132, 90),
            (152, 35),
            (160, 0),
        ],
        &[],
    );
}

#[test]
fn extra_turns_require_their_own_binding() {
    let w = |y| [(0, 0), (25, 100), (50, y), (75, 100), (100, 0)];
    let left_up_right_down = |d| [(200, 100), (0, 100), (0, 0), (d, 0), (d, d)];
    let copy = GestureShape::from_polyline(COPY).unwrap();

    // 每组第一笔原本会靠手写补偿命中，第二笔仅凭逐点相似度就能越过门槛。
    for (simple, extra) in [
        (PASTE, w(50)),
        (PASTE, w(70)),
        (BACKSPACE, left_up_right_down(35)),
        (BACKSPACE, left_up_right_down(20)),
    ] {
        check(&extra, &[]);
        let original = GestureShape::from_polyline(simple).unwrap();
        let separate = GestureShape::from_polyline(&extra).unwrap();
        assert_eq!(
            original.compare_stroke(&separate),
            Err(GestureMismatch::ExtraTurn)
        );
        assert_eq!(
            separate.compare_stroke(&original),
            Err(GestureMismatch::MissingTurn)
        );
        let score = original.match_score(&separate);
        assert!(score < GESTURE_ACCEPT, "{extra:?} {score}");
        assert_eq!(score, separate.match_score(&original));

        let both = [copy, original, separate];
        check_with_templates(both, simple, &[2]);
        check_with_templates(both, &extra, &[3]);
    }

    // 单独注册 W 后，手写稍有偏差也应只命中 W。
    let variant = [(0, 0), (24, 96), (50, 53), (77, 100), (104, 0)];
    check(&variant, &[]);
    let both = [COPY, PASTE, &w(50)[..]].map(|p| GestureShape::from_polyline(p).unwrap());
    check_with_templates(both, &variant, &[3]);
}

#[test]
fn a_clear_return_after_the_second_leg_stays_distinct_from_left_then_up() {
    // 顶端转向右侧时，轨迹相对首尾连线仍只有一个峰，但已经沿连线明显后退。
    let corner = GestureShape::from_polyline(BACKSPACE).unwrap();
    let copy = GestureShape::from_polyline(COPY).unwrap();
    let right = [(200, 100), (0, 100), (0, 0), (40, 0)];
    let down = [(200, 100), (0, 100), (0, 0), (0, 45)];
    for points in [right, down] {
        check(&points, &[]);
        let separate = GestureShape::from_polyline(&points).unwrap();
        assert!(corner.similarity(&separate) >= GESTURE_ACCEPT);
        assert!(!corner.same_template(&separate));
        check_with_templates([copy, corner, separate], &points, &[3]);
    }
}

#[test]
fn a_tiny_release_on_a_minimum_length_corner_is_not_an_extra_turn() {
    let template = GestureShape::from_polyline(BACKSPACE).unwrap();
    for start in [(20, 12), (22, 10)] {
        for dx in -2..=2 {
            for dy in -2..=2 {
                let mut trace = GestureTrace::new(start);
                for point in [(0, start.1), (0, 0), (dx, dy)] {
                    trace.push(point);
                }
                let sample = trace.shape().unwrap();
                assert!(
                    template.match_score(&sample) >= GESTURE_ACCEPT,
                    "{start:?} {dx} {dy}"
                );
            }
        }
    }
    // 这段回拉恰好使总长达到 32 px，不得截掉或改变原来的长度规则。
    let points = [(20, 10), (0, 10), (0, 0), (0, 2)];
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    assert_eq!(trace.shape(), GestureShape::from_polyline(&points));
}

#[test]
fn slight_retraces_on_release_keep_paste_and_backspace() {
    check(&[(0, 0), (50, 100), (100, 0), (96, 8)], &[2]);
    check(&[(200, 100), (0, 100), (0, 0), (5, 0), (5, 6)], &[3]);
}

// 按实际鼠标包送入坐标，不补插值。松手包先更新位置，再用同一时间处理抬起。
fn check_release_packets(mut engine: Engine, points: &[(i32, i32)], expected: &[u64]) {
    engine.pointer_moved(points[0], 0);
    let down = input(&mut engine, InputKind::Down(MIDDLE), 1);
    assert!(down.consume && down.triggered.is_empty() && down.replay.is_empty());
    for (i, &point) in points.iter().enumerate().skip(1) {
        assert_eq!(
            engine.pointer_moved(point, i as u64 * 10),
            Decision::default()
        );
    }
    let now = (points.len() as u64 - 1) * 10;
    let up = input(&mut engine, InputKind::Up(MIDDLE), now);
    assert!(up.consume && up.replay.is_empty());
    assert_eq!(up.triggered, expected, "{points:?}");
    assert_eq!(engine.take_gesture_choice(), None);
    assert_eq!(
        input(&mut engine, InputKind::Up(MIDDLE), now + 1),
        Decision::default()
    );
}

#[test]
fn sudden_offset_on_press_preserves_the_full_shape_and_only_retries_on_a_miss() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for (points, id) in [
        ([(0, 4), (0, 0), (8, 14), (16, 0)], 2),
        ([(17, 12), (20, 12), (0, 12), (0, 0)], 3),
    ] {
        let mut stroke = GestureTrace::new(points[0]);
        for &p in &points[1..] {
            stroke.push(p);
        }
        let full = GestureShape::from_polyline(&points).unwrap();
        assert_eq!(stroke.shape(), Ok(full));
        assert!(
            templates
                .iter()
                .all(|t| t.match_score(&full) < GESTURE_ACCEPT)
        );
        let expected = GestureShape::from_polyline(&points[1..]).unwrap();
        assert_eq!(
            stroke.correction(),
            Some(GestureCorrection::Start(expected))
        );
        check_release_packets(middle_engine(templates), &points, &[id]);
        let [copy, paste, back] = templates;
        check_release_packets(middle_engine([copy, paste, back, full]), &points, &[4]);
        assert_eq!(stroke.origin(), points[0]);
        assert_eq!(stroke.shape(), Ok(full));
    }
}

#[test]
fn split_press_offsets_keep_the_real_start_and_yield_to_full_bindings() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    // 第一个采样点离按下处 3 px。再前进 1 px 才转向，少算这一步会让主体不足 32 px。
    let paste = [
        (0, 4),
        (0, 3),
        (0, 2),
        (0, 1),
        (0, 0),
        (1, 1),
        (1, 2),
        (2, 4),
        (4, 7),
        (8, 14),
        (16, 0),
    ];
    let back = [
        (16, 12),
        (17, 12),
        (18, 12),
        (19, 12),
        (20, 12),
        (19, 12),
        (18, 12),
        (0, 12),
        (0, 0),
    ];
    let three_px = [(17, 12), (18, 12), (19, 12), (20, 12), (0, 12), (0, 0)];
    let copy = [
        (9, -2),
        (10, -2),
        (11, -1),
        (12, -1),
        (13, 0),
        (5, 0),
        (0, 6),
        (0, 14),
        (5, 20),
        (13, 20),
    ];
    for (points, id) in [
        (&paste[..], 2),
        (&back[..], 3),
        (&three_px[..], 3),
        (&copy[..], 1),
    ] {
        let repeated: Vec<_> = points.iter().flat_map(|&p| [p, p]).collect();
        for packets in [points, &repeated[..]] {
            let mut trace = GestureTrace::new(packets[0]);
            for &point in &packets[1..] {
                trace.push(point);
            }
            let full = trace.shape().unwrap();
            let Some(GestureCorrection::Start(body)) = trace.correction() else {
                panic!("分包起笔未得到复核轨迹 {packets:?}");
            };
            assert_ne!(full, body);
            assert!(
                templates
                    .iter()
                    .all(|t| t.match_score(&full) < GESTURE_ACCEPT)
            );
            assert_eq!(trace.origin(), packets[0]);
            assert_eq!(trace.shape(), Ok(full));
            check_release_packets(middle_engine(templates), packets, &[id]);
            let [copy, paste, backspace] = templates;
            check_release_packets(middle_engine([copy, paste, backspace, full]), packets, &[4]);
        }
    }
}

#[test]
fn opening_buffer_overflow_disables_only_the_retry() {
    let short = &[(16, 11), (17, 11), (18, 11), (18, 12), (19, 12)][..];
    let long = &[(16, 10), (17, 10), (17, 11), (18, 11), (19, 11), (19, 12)][..];
    let rest = [(20, 12), (19, 12), (18, 12), (17, 12), (0, 12), (0, 0)];
    for (prefix, retry) in [(short, true), (long, false)] {
        let mut stroke = GestureTrace::new(prefix[0]);
        for &p in prefix[1..].iter().chain(&rest) {
            stroke.push(p);
        }
        let original = stroke.shape().unwrap();
        assert_eq!(stroke.correction().is_some(), retry);
        let packets = [prefix, &rest].concat();
        check_release_packets(middle_engine([original]), &packets, &[1]);
    }
}

#[test]
fn split_press_offsets_reject_overshoot_and_repeated_turns() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for points in [
        // 到过 5 px 后又回到 3 px，不能只看首个采样点。
        [(15, 12), (18, 12), (20, 12), (18, 12), (-2, 12), (-2, 0)],
        // 间距内先往返再延伸，不能当成一次向右的偏移。
        [(17, 12), (19, 12), (18, 12), (20, 12), (0, 12), (0, 0)],
        // 后一段斜移与主笔几乎共线，但它仍在延长首段，已经走到第 5 px。
        [(21, 17), (21, 14), (21, 13), (20, 12), (0, 12), (0, 0)],
    ] {
        let mut trace = GestureTrace::new(points[0]);
        for &point in &points[1..] {
            trace.push(point);
        }
        assert_eq!(trace.correction(), None, "{points:?}");
        check_release_packets(middle_engine(templates), &points, &[]);
    }
}

#[test]
fn start_correction_keeps_the_original_corner_and_final_mouse_packet() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for (points, id) in [
        ([(0, 4), (0, 0), (7, 13), (8, 15), (16, 0)], 2),
        ([(17, 12), (20, 12), (0, 12), (0, 2), (0, 0)], 3),
    ] {
        let mut stroke = GestureTrace::new(points[0]);
        for &p in &points[1..] {
            stroke.push(p);
        }
        assert!(matches!(
            stroke.correction(),
            Some(GestureCorrection::Start(_))
        ));
        check_release_packets(middle_engine(templates), &points, &[id]);
    }
}

#[test]
fn start_correction_skips_tiny_bodies_straight_lines_and_deliberate_leading_strokes() {
    for points in [
        &[(17, 10), (20, 10), (0, 10), (0, 0)][..],
        &[(47, 20), (50, 20), (0, 20), (0, 0)],
        &[(24, 12), (20, 12), (0, 12), (0, 0)],
        &[(15, 12), (20, 12), (0, 12), (0, 0)],
        &[(0, 5), (0, 2), (0, 0), (8, 14), (16, 0)],
        &[(18, 9), (20, 9), (20, 12), (0, 12), (0, 0)],
        &[(20, 20), (20, 16), (20, 12), (0, 12), (0, 0)],
        &[(0, 4), (0, 0), (20, 0), (40, 0)],
    ] {
        let mut stroke = GestureTrace::new(points[0]);
        for &p in &points[1..] {
            stroke.push(p);
        }
        assert_eq!(stroke.correction(), None, "{points:?}");
    }
}

#[test]
fn short_release_retraces_yield_to_complete_stroke_bindings() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for (start, turn, end, id) in [
        ((0, 0), (8, 14), (16, 0), 2),
        ((20, 12), (0, 12), (0, 0), 3),
    ] {
        let first = (end.0, 3);
        let last = (end.0, 4);
        for points in [
            &[start, turn, end, first][..],
            &[start, turn, end, (end.0, 1), (end.0, 2), first, last][..],
            &[start, turn, end, last][..],
            &[start, turn, end, first, last][..],
            &[start, turn, end, last, last][..],
        ] {
            let mut trace = GestureTrace::new(start);
            for &point in &points[1..] {
                trace.push(point);
            }
            let full = GestureShape::from_polyline(points).unwrap();
            assert_eq!(trace.shape(), Ok(full), "{points:?}");
            check_release_packets(middle_engine(templates), points, &[id]);

            let [copy, paste, backspace] = templates;
            let both = [copy, paste, backspace, full];
            check_release_packets(middle_engine(both), points, &[4]);
            check_release_packets(middle_engine(both), &[start, turn, end], &[id]);
        }
        for dy in [5, 8] {
            check_release_packets(
                middle_engine(templates),
                &[start, turn, end, (end.0, dy)],
                &[],
            );
        }
    }
}

#[test]
fn release_check_ignores_straight_templates_and_deliberate_extra_turns() {
    let straight = GestureShape::from_polyline(&[(0, 0), (100, 0)]).unwrap();
    let points = [(0, 0), (11, 12), (22, 0), (18, 4)];
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    let shortened = trace.release_variant().unwrap();
    assert!(straight.match_score(&shortened) >= GESTURE_ACCEPT);
    assert_eq!(straight.release_score(&shortened), 0);
    check_release_packets(middle_engine([straight]), &points, &[]);

    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    // 末尾是连续两个短拐角，去掉最后一段会误中退格。
    let hook = [(26, 14), (0, 14), (0, 4), (0, 0), (4, 0), (4, 4)];
    check_release_packets(middle_engine([back]), &hook, &[]);
    // 采样间距内的横移不能跟后续的竖移合并为一次斜向回拉。
    let tiny = [(20, 12), (0, 12), (0, 0), (2, 0), (2, 1), (2, 3)];
    let mut trace = GestureTrace::new(tiny[0]);
    for &point in &tiny[1..] {
        trace.push(point);
    }
    assert!(trace.release_variant().is_none());
    check_release_packets(middle_engine([back]), &tiny, &[]);
}

#[test]
fn release_retrace_cannot_promote_a_stroke_shorter_than_the_minimum() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    // 前两段共 30 px。回拉不能把这两段单独拿去匹配，继续向上则是有效笔画。
    for (dy, expected) in [(4, &[][..]), (-4, &[3][..])] {
        let points = [(20, 10), (0, 10), (0, 0), (0, dy)];
        check_release_packets(middle_engine(templates), &points, expected);
    }
}

// 高 100 的下半椭圆，每 22.5° 取一点。横坐标按宽度的千分比取整。
fn half_ellipse(width: i32) -> [(i32, i32); 9] {
    [
        (0, 0),
        (38, 38),
        (146, 71),
        (309, 92),
        (500, 100),
        (691, 92),
        (854, 71),
        (962, 38),
        (1000, 0),
    ]
    .map(|(x, y)| ((x * width + 500) / 1000, y))
}

#[test]
fn sharp_v_and_round_u_stay_distinct_even_above_the_duplicate_threshold() {
    let copy = GestureShape::from_polyline(COPY).unwrap();
    let backspace = GestureShape::from_polyline(BACKSPACE).unwrap();
    let narrow = [(0, 0), (30, 100), (60, 0)];
    for (sharp, width, raw) in [(PASTE, 70, 854), (PASTE, 30, 710), (&narrow[..], 40, 909)] {
        let round = half_ellipse(width);
        let v = GestureShape::from_polyline(sharp).unwrap();
        let u = GestureShape::from_polyline(&round).unwrap();
        assert_eq!(v.similarity(&u), raw);
        assert_eq!(v.compare_stroke(&u), Err(GestureMismatch::TooRound));
        assert_eq!(u.compare_stroke(&v), Err(GestureMismatch::TooSharp));
        assert!(!v.same_template(&u) && !u.same_template(&v));
        assert!(v.match_score(&u) < GESTURE_ACCEPT);
        assert_eq!(v.match_score(&u), u.match_score(&v));
        check_with_templates([copy, v, backspace], &round, &[]);

        // 同一中键上另存 U 后，两笔松手时各自只触发一次，不弹出选择框。
        let both = [copy, v, u];
        check_with_templates(both, sharp, &[2]);
        check_with_templates(both, &round, &[3]);
    }
}

#[test]
fn between_round_u_and_sharp_v_keeps_both_candidates_for_the_picker() {
    let mut engine = middle_engine([
        GestureShape::from_polyline(COPY).unwrap(),
        GestureShape::from_polyline(&[(0, 0), (30, 100), (60, 0)]).unwrap(),
        GestureShape::from_polyline(&half_ellipse(40)).unwrap(),
    ]);
    // 两个模板逐点相似度超过判重线，画在中间时不能只留下注册较早的 V。
    engine.pointer_moved((0, 0), 0);
    assert!(input(&mut engine, InputKind::Down(MIDDLE), 1).consume);
    for point in [(10, 50), (18, 90), (25, 100), (32, 90), (40, 50), (50, 0)] {
        assert_eq!(engine.pointer_moved(point, 2), Decision::default());
    }
    let up = input(&mut engine, InputKind::Up(MIDDLE), 3);
    assert!(up.consume && up.triggered.is_empty() && up.replay.is_empty());
    let choice = engine.take_gesture_choice().unwrap();
    let mut ids: Vec<_> = choice.candidates().map(|(id, _)| id).collect();
    ids.sort_unstable();
    assert_eq!(ids, [2, 3]);
    assert!(engine.take_gesture_choice().is_none());
}

#[test]
fn small_roundings_preserve_v_and_left_then_up_while_copy_requires_a_curve() {
    let rounded_v = [
        (0, 0),
        (35, 82),
        (42, 94),
        (50, 98),
        (58, 94),
        (65, 82),
        (100, 0),
    ];
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    assert!(paste.same_template(&drawn(&rounded_v)));
    check(&rounded_v, &[2]);
    check(
        &[(200, 100), (100, 100), (50, 90), (15, 70), (0, 40), (0, 0)],
        &[3],
    );
    check(
        &[
            (80, 0),
            (34, 10),
            (8, 26),
            (0, 50),
            (8, 74),
            (34, 90),
            (80, 100),
        ],
        &[1],
    );
    check(&[(60, 0), (0, 50), (60, 100)], &[]);
}

#[test]
fn tall_left_then_up_retries_only_when_the_full_stroke_has_no_match() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let wide = templates[2];
    for (width, height) in [(12, 24), (12, 32), (50, 100)] {
        let points = [(width, height), (0, height), (0, 0)];
        let stroke = trace(&points);
        let full = stroke.shape().unwrap();
        assert!(wide.match_score(&full) < GESTURE_ACCEPT);
        assert!(stroke.correction().unwrap().score(&wide) >= GESTURE_ACCEPT);
        check_release_packets(middle_engine(templates), &points, &[3]);
    }

    // 等长模板原本就能命中这笔，宽模板的复核不能让它弹出选择框。
    let points = [(12, 24), (0, 24), (0, 0)];
    let equal = shape(&[Left, Up]);
    assert!(equal.match_score(&drawn(&points)) >= GESTURE_ACCEPT);
    check_release_packets(middle_engine([wide, equal]), &points, &[2]);
    check_release_packets(middle_engine([equal, wide]), &points, &[1]);
}

#[test]
fn short_last_leg_retries_only_after_a_complete_miss() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let back = templates[2];
    let straight = shape(&[Left]);
    for (width, height) in [
        (120, 20),
        (120, 18),
        (120, 16),
        (150, 20),
        (160, 20),
        (96, 12),
    ] {
        let points = [(width, height), (0, height), (0, 0)];
        let stroke = trace(&points);
        let full = stroke.shape().unwrap();
        assert!(back.match_score(&full) < GESTURE_ACCEPT, "{points:?}");
        let retry = stroke.correction().unwrap();
        assert!(matches!(
            retry,
            GestureCorrection::ShortLast {
                directions: [Left, Up],
                ..
            }
        ));
        assert_eq!(retry.score(&back), GESTURE_ACCEPT);
        assert_eq!(retry.score(&straight), 0);
        // 快速划过只收到一个拐点，抬起包才带来第二段。
        check_release_packets(middle_engine(templates), &points, &[3]);
        // 用户单独设置了长横短竖的手势，或整笔本已能触发直线时，不应改派或询问。
        check_release_packets(middle_engine([back, full]), &points, &[2]);
        check_release_packets(middle_engine([back, straight]), &points, &[2]);
    }
    // 横段和竖段分别偏离 1 px，方向和单调性仍然明确。
    let wobble = [(120, 16), (81, 15), (42, 16), (0, 16), (-1, 9), (0, 0)];
    check_release_packets(middle_engine(templates), &wobble, &[3]);
    check_release_packets(
        middle_engine(templates),
        &[(120, 23), (0, 20), (-2, 0)],
        &[3],
    );
}

#[test]
fn short_last_leg_cannot_bypass_an_unavailable_full_stroke() {
    check_unavailable_corner(&[(120, 16), (0, 16), (0, 0)]);
}

fn check_unavailable_corner(points: &[(i32, i32)]) {
    let gesture = |id, path: &[(i32, i32)]| {
        spec(
            id,
            &[],
            Activation::Gesture {
                button: MIDDLE,
                shape: GestureShape::from_polyline(path).unwrap(),
            },
        )
    };
    let mut unavailable = gesture(2, points);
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
        check_release_packets(engine, points, expected);
    }
}

#[test]
fn short_last_leg_requires_distinct_axes_sufficient_travel_and_no_reversals() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    for points in [
        &[(120, 0), (0, 0)][..],
        &[(120, 16), (0, 0)],
        &[(120, 4), (0, 4), (0, 0)],
        &[(80, 11), (0, 11), (0, 0)],
        &[(120, 12), (0, 12), (0, 0)],
        &[(120, 16), (0, 16), (5, 0)],
        &[(120, 16), (0, 16), (0, 32)],
        &[(0, 0), (0, 16), (120, 16)],
        &[(120, 16), (120, 0), (0, 0)],
        &[(120, 16), (40, 16), (52, 16), (0, 16), (0, 0)],
        &[(120, 16), (0, 16), (0, 8), (0, 12), (0, 0)],
        &[(120, 16), (0, 16), (3, 9), (0, 0)],
        &[(120, 16), (0, 16), (0, 0), (0, 4)],
    ] {
        check_release_packets(middle_engine([back]), points, &[]);
    }
}

#[test]
fn tall_corner_retry_preserves_direction_turn_order_and_minimum_length() {
    let wide = GestureShape::from_polyline(BACKSPACE).unwrap();
    for points in [
        &[(0, 0), (0, 24), (12, 24)][..],
        &[(12, 24), (12, 0), (0, 0)],
        &[(12, 32), (0, 0)],
        &[(12, 24), (0, 24), (0, 0), (8, 0)],
        // 第二段中途折返。即使首尾和主转角相近，也不能补为退格。
        &[(55, 119), (0, 122), (0, 36), (8, 48), (-3, 0)],
        &[(25, 46), (10, 47), (10, 31), (0, 32), (0, 0)],
        &[(10, 21), (0, 21), (0, 0)],
    ] {
        check_release_packets(middle_engine([wide]), points, &[]);
    }
}

#[test]
fn similar_turns_with_distinct_proportions_stay_independently_addressable() {
    let wide = GestureShape::from_polyline(BACKSPACE).unwrap();
    let equal = shape(&[Left, Up]);
    assert!(wide.similarity(&equal) < GESTURE_ACCEPT);
    let adjusted = wide.match_score(&equal);
    assert!(adjusted >= GESTURE_ACCEPT);
    assert!(adjusted + GESTURE_CLOSE_MARGIN < GESTURE_DUPLICATE);
    assert_eq!(adjusted, equal.match_score(&wide));
    let binding = |id, shape| {
        spec(
            id,
            &[],
            Activation::Gesture {
                button: MIDDLE,
                shape,
            },
        )
    };
    let mut engine = Engine::new(vec![binding(1, wide), binding(2, equal)]).unwrap();
    for (i, width) in [200, 100, 140].into_iter().enumerate() {
        let now = i as u64 * 100;
        engine.pointer_moved((width, 100), now);
        assert!(input(&mut engine, InputKind::Down(MIDDLE), now).consume);
        stroke(&mut engine, (width, 100), (0, 100), now + 20);
        stroke(&mut engine, (0, 100), (0, 0), now + 40);
        let up = input(&mut engine, InputKind::Up(MIDDLE), now + 60);
        assert!(up.consume && up.replay.is_empty());
        if width == 140 {
            assert!(up.triggered.is_empty());
            let choice = engine.take_gesture_choice().unwrap();
            let mut ids: Vec<_> = choice.candidates().map(|(id, _)| id).collect();
            ids.sort_unstable();
            assert_eq!(ids, [1, 2]);
        } else {
            assert_eq!(up.triggered, [i as u64 + 1]);
            assert_eq!(engine.take_gesture_choice(), None);
        }
    }
}

#[test]
fn a_returning_arc_must_not_become_a_left_then_up_corner() {
    let arc = [
        (200, 90),
        (150, 100),
        (80, 100),
        (34, 88),
        (5, 70),
        (0, 48),
        (18, 27),
        (75, 0),
    ];
    let corner = GestureShape::from_polyline(BACKSPACE).unwrap();
    let curve = GestureShape::from_polyline(&arc).unwrap();
    assert!(corner.similarity(&curve) >= GESTURE_ACCEPT);
    assert_eq!(
        corner.compare_stroke(&curve),
        Err(GestureMismatch::DifferentEndpoints)
    );
    assert!(corner.match_score(&curve) < GESTURE_ACCEPT);
    assert_eq!(corner.match_score(&curve), curve.match_score(&corner));
    check(&arc, &[]);
}

#[test]
fn reversed_strokes_straight_lines_and_wrong_turns_stay_unmatched() {
    for original in [COPY, PASTE, BACKSPACE] {
        let template = GestureShape::from_polyline(original).unwrap();
        assert_eq!(template.reversed().reversed(), template);
        assert_eq!(template.compare_stroke(&template), Ok(1000));
        assert!(template.match_score(&template.reversed()) < GESTURE_ACCEPT);
        check(&original.iter().rev().copied().collect::<Vec<_>>(), &[]);
    }
    for end in [(0, 100), (200, 100), (100, 0), (100, 200), (0, 0)] {
        check(&[(100, 100), end], &[]);
    }
    check(&[(0, 100), (50, 0), (100, 100)], &[]);
    check(&[(0, 100), (200, 100), (200, 0)], &[]);
    check(&[(0, 0), (100, 100), (0, 100), (100, 0)], &[]);
}
