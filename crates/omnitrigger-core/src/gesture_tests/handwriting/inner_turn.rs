use super::*;

#[test]
fn inner_reversals_are_distinct_even_above_the_duplicate_threshold() {
    let mut folded_c = COPY.to_vec();
    folded_c.insert(5, (0, 30));
    folded_c.insert(6, (0, 50));
    for (plain, folded, direct) in [
        (
            PASTE,
            &[(0, 0), (40, 80), (26, 80), (50, 100), (100, 0)][..],
            901,
        ),
        (
            PASTE,
            &[(0, 0), (30, 60), (10, 60), (30, 60), (50, 100), (100, 0)],
            806,
        ),
        (COPY, &folded_c, 824),
    ] {
        let [a, b] = [plain, folded].map(|p| GestureShape::from_polyline(p).unwrap());
        assert_eq!(a.similarity(&b), direct);
        assert_eq!(a.compare_stroke(&b), Err(GestureMismatch::ExtraTurn));
        assert_eq!(b.compare_stroke(&a), Err(GestureMismatch::MissingTurn));
        assert!(!a.same_template(&b) && !b.same_template(&a));

        // 单独注册一笔时，另一笔不能通过松手复核借用它的动作。
        check_release_packets(middle_engine([a]), folded, &[]);
        check_release_packets(middle_engine([b]), plain, &[]);
        check_release_packets(middle_engine([a, b]), plain, &[1]);
        check_release_packets(middle_engine([a, b]), folded, &[2]);
    }
}

#[test]
fn a_few_pixels_of_wobble_can_retry_but_must_yield_to_a_saved_fold() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let points = [(0, 0), (8, 16), (5, 16), (10, 20), (20, 0)];
    let folded = GestureShape::from_polyline(&points).unwrap();
    assert_eq!(
        paste.compare_stroke(&folded),
        Err(GestureMismatch::ExtraTurn)
    );
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    let retry = trace.correction().unwrap();
    assert!(matches!(retry, GestureCorrection::SmallJitter(_)));
    assert!(retry.score(&paste) >= GESTURE_ACCEPT);
    check_release_packets(middle_engine([paste]), &points, &[1]);
    check_release_packets(middle_engine([paste, folded]), &points, &[2]);

    // 形状相同，物理位移增大后不能继续忽略回拉。
    let large = points.map(|(x, y)| (x * 3, y * 3));
    assert!(folded.same_template(&GestureShape::from_polyline(&large).unwrap()));
    check_release_packets(middle_engine([paste]), &large, &[]);
    check_release_packets(middle_engine([paste, folded]), &large, &[2]);
}

#[test]
fn tiny_body_rechecks_real_motion_without_losing_release_correction() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    for points in [
        [(0, 0), (16, 32), (10, 32), (21, 42), (42, 0)],
        [(0, 0), (8, 16), (3, 16), (11, 22), (22, 0)],
    ] {
        // 采样后的投影小于 4 px，实际按住途中向左回拉了 6 或 5 px。
        check_release_packets(middle_engine([paste]), &points, &[]);
    }
    let released = [(0, 0), (5, 9), (2, 9), (13, 22), (26, 0), (25, 4)];
    check_release_packets(middle_engine([paste]), &released, &[1]);
    // 真实的中途折返仍可纠正松手偏移，只能派发到带折返的独立手势。
    let released_fold = [(0, 0), (8, 16), (2, 16), (10, 20), (20, 0), (18, 4)];
    let saved = GestureShape::from_polyline(&released_fold[..5]).unwrap();
    check_release_packets(middle_engine([paste]), &released_fold, &[]);
    check_release_packets(middle_engine([paste, saved]), &released_fold, &[2]);
}

#[test]
fn an_inner_dip_in_either_leg_is_not_a_clean_v() {
    let paste = GestureShape::from_polyline(PASTE).unwrap();
    let leading = [(0, 0), (35, 70), (27, 54), (50, 100), (100, 0)];
    let mut trailing = leading.map(|(x, y)| (100 - x, y));
    trailing.reverse();
    for path in [leading, trailing] {
        let folded = GestureShape::from_polyline(&path).unwrap();
        assert_eq!(
            paste.compare_stroke(&folded),
            Err(GestureMismatch::ExtraTurn)
        );
        check_release_packets(middle_engine([paste]), &path, &[]);
        check_release_packets(middle_engine([folded, paste]), &path, &[1]);
    }
}

#[test]
fn small_endpoint_jitter_and_the_top_of_an_open_c_are_not_inner_turns() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for (plain, id) in [(COPY, 1), (PASTE, 2)] {
        let (x, y) = plain[0];
        let (u, v) = *plain.last().unwrap();
        for d in [-2, -1, 1, 2] {
            let mut points = plain.to_vec();
            points.insert(0, (x + d, y + d));
            points.push((u - d, v + d));
            check_release_packets(middle_engine(templates), &points, &[id]);
        }
    }

    // 起笔先向上绕过弧顶，之后一路向下。不能把越过起点的部分当成中途折返。
    let mut open = COPY.to_vec();
    open[0] = (70, 22);
    assert!(templates[0].same_template(&GestureShape::from_polyline(&open).unwrap()));
    check_release_packets(middle_engine(templates), &open, &[1]);
    check_release_packets(middle_engine(templates), &CIRCLE[1..CIRCLE.len() - 1], &[1]);
}
