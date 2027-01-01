use super::*;

// 轮廓长约 32.34 px，按 3 px 间距采样后仅剩 31.21 px。
const ARC: [(i32, i32); 17] = [
    (10, 3),
    (9, 1),
    (7, 0),
    (5, 0),
    (4, 0),
    (2, 1),
    (1, 3),
    (0, 5),
    (0, 7),
    (0, 9),
    (1, 11),
    (2, 13),
    (4, 14),
    (5, 14),
    (7, 14),
    (9, 13),
    (10, 11),
];

fn packets(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    assert!(trace.started());
    trace
}

#[test]
fn a_short_c_keeps_its_contour_and_yields_to_its_own_binding() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let saved = packets(&ARC).shape().unwrap();
    let repeated: Vec<_> = ARC.into_iter().flat_map(|p| [p, p]).collect();
    let translated = ARC.map(|(x, y)| (i32::MAX - 10 + x, i32::MIN + y));
    for points in [&ARC[..], &repeated, &translated] {
        assert_eq!(packets(points).shape(), Ok(saved));
        check_release_packets(middle_engine(templates), points, &[1]);
        check_release_packets(middle_engine([templates[0], saved]), points, &[2]);
    }
}

#[test]
fn a_half_open_c_meets_the_length_minimum_before_sampling() {
    // 开口恰好占高度的一半。凸轮廓长 33.27 px，普通采样只剩 31.97 px。
    let mut points = ARC;
    *points.last_mut().unwrap() = (10, 10);
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let saved = packets(&points).shape().unwrap();
    check_release_packets(middle_engine(templates), &points, &[1]);
    check_release_packets(middle_engine([templates[0], saved]), &points, &[2]);
}

#[test]
fn a_nearly_tangent_pixel_step_at_one_end_does_not_discard_a_short_arc() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for (i, y) in [(0, 3), (ARC.len() - 1, 11)] {
        // 开口两端相差 1 px。相邻的竖直小步偏出首尾连线不足 1 px。
        let mut points = ARC;
        points[i] = (9, y);
        let full = packets(&points).shape().unwrap();
        check_release_packets(middle_engine(templates), &points, &[1]);
        check_release_packets(middle_engine([templates[0], full]), &points, &[2]);
        // 再向内收一个像素就明显绕出了开口，不能用这一段补足长度。
        points[i] = (8, y);
        let mut trace = GestureTrace::new(points[0]);
        let mut engine = middle_engine(templates);
        engine.pointer_moved(points[0], 0);
        assert!(input(&mut engine, InputKind::Down(MIDDLE), 0).consume);
        for &point in &points[1..] {
            trace.push(point);
            assert_eq!(engine.pointer_moved(point, 10), Decision::default());
        }
        assert_eq!(trace.shape(), Err(GestureShapeError::TooShort));
        let up = input(&mut engine, InputKind::Up(MIDDLE), 20);
        assert!(up.consume && up.triggered.is_empty() && engine.take_gesture_choice().is_none());
        if i == 0 {
            // 起点向内移后没有走出起步半径，仍作为普通中键点击交还。
            assert_eq!(up.replay, [InputKind::Down(MIDDLE), InputKind::Up(MIDDLE)]);
        } else {
            assert!(up.replay.is_empty());
        }
    }
}

#[test]
fn a_long_enough_contour_still_requires_a_half_width_opening_and_no_folds() {
    // 轮廓都超过 32 px。第一笔只差 1 px 就能跨过半幅，第二笔接近闭环。
    let narrow = [
        (10, 3),
        (7, 0),
        (4, 0),
        (2, 1),
        (0, 5),
        (0, 8),
        (2, 12),
        (4, 13),
        (7, 13),
        (9, 12),
        (10, 9),
    ];
    let almost_closed = [
        (6, 3),
        (4, 0),
        (2, 0),
        (0, 5),
        (0, 10),
        (1, 14),
        (2, 15),
        (4, 15),
        (5, 14),
        (6, 7),
    ];
    // 半幅开口仍在，但中间多画了一个折角，三个点都在采样间距内。
    let mut folded = ARC.to_vec();
    *folded.last_mut().unwrap() = (10, 10);
    folded.splice(8..8, [(1, 5), (1, 4), (0, 4)]);
    let copy = GestureShape::from_polyline(COPY).unwrap();
    for points in [&narrow[..], &almost_closed, &folded] {
        assert_eq!(
            packets(points).shape(),
            Err(GestureShapeError::TooShort),
            "{points:?}"
        );
        check_release_packets(middle_engine([copy]), points, &[]);
    }
}

#[test]
fn short_arc_recovery_keeps_direction_and_orientation() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let mut reversed = ARC;
    reversed.reverse();
    for points in [reversed, ARC.map(|(x, y)| (-x, y))] {
        let saved = packets(&points).shape().unwrap();
        check_release_packets(middle_engine(templates), &points, &[]);
        check_release_packets(middle_engine([saved]), &points, &[1]);
    }
}

#[test]
fn a_recovered_arc_inside_the_start_radius_still_requires_a_close_match() {
    let points = [
        (9, 6),
        (8, 3),
        (7, 2),
        (6, 1),
        (5, 0),
        (3, 0),
        (2, 1),
        (1, 3),
        (0, 4),
        (0, 7),
        (0, 9),
        (0, 11),
        (1, 13),
        (2, 15),
        (3, 16),
        (5, 16),
        (6, 16),
        (7, 14),
    ];
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    let full = trace.compact_candidate().unwrap();
    let copy = GestureShape::from_polyline(COPY).unwrap();
    assert!(copy.match_score(&full) >= GESTURE_ACCEPT);
    assert!(!copy.matches_compact_arc(&full));
    let miss = compact_release(&mut middle_engine([copy]), &points, 200);
    assert!(miss.consume && miss.triggered.is_empty());
    assert_eq!(
        miss.replay,
        [InputKind::Down(MIDDLE), InputKind::Up(MIDDLE)]
    );
    let hit = compact_release(&mut middle_engine([full]), &points, 200);
    assert!(hit.consume && hit.replay.is_empty());
    assert_eq!(hit.triggered, [1]);
}

#[test]
fn an_undersized_arc_cannot_gain_length_from_a_reversal_hook_or_jitter() {
    let short = &ARC[..16];
    let mut reversed = ARC.to_vec();
    reversed.insert(8, (0, 4));
    let mut hooked = short.to_vec();
    hooked.extend([(8, 12), (7, 13)]);
    // 真实轮廓少了最后一段，左右各抖 1 px 才使累计路程超过 32 px。
    let mut jitter = short.to_vec();
    jitter.splice(9..9, [(1, 7), (0, 7)]);
    let mut overflow = ARC.to_vec();
    // 共 49 个点，刚好超过复核容量。每包间隔 10 ms，起笔仍在时限内。
    overflow.splice(9..9, [(1, 7), (0, 7)].repeat(16));
    let copy = GestureShape::from_polyline(COPY).unwrap();
    for points in [short, &reversed, &hooked, &jitter, &overflow] {
        assert_eq!(
            packets(points).shape(),
            Err(GestureShapeError::TooShort),
            "{points:?}"
        );
        check_release_packets(middle_engine([copy]), points, &[]);
    }
}
