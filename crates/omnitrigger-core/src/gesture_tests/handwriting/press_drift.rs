use super::*;

fn recorded(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    trace
}

fn check_drift(points: &[(i32, i32)], pivot: usize, id: u64) {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let trace = recorded(points);
    let full = trace.shape().unwrap();
    let body = recorded(&points[pivot..]).shape().unwrap();
    assert_ne!(full, body);
    assert!(
        templates
            .iter()
            .all(|t| t.match_score(&full) < GESTURE_ACCEPT),
        "{points:?}"
    );
    assert_eq!(
        trace.correction(),
        Some(GestureCorrection::Start(body)),
        "{points:?}"
    );
    assert_eq!(trace.shape(), Ok(full));
    assert_eq!(trace.origin(), points[0]);
    check_release_packets(middle_engine(templates), points, &[id]);
    let [copy, paste, back] = templates;
    check_release_packets(middle_engine([copy, paste, back, full]), points, &[4]);
}

#[test]
fn a_small_opposite_start_yields_to_the_full_stroke_if_bound() {
    check_drift(&[(0, 5), (0, 0), (12, 23), (24, 0)], 1, 2);
    check_drift(&[(0, 6), (0, 0), (15, 27), (30, 0)], 1, 2);
    check_drift(
        &[(15, 0), (20, 0), (9, 0), (0, 8), (0, 20), (8, 28), (20, 28)],
        1,
        1,
    );
    check_drift(&[(34, 20), (40, 20), (0, 20), (0, 0)], 1, 3);
    check_drift(&[(34, 20), (40, 20), (2, 20), (0, 20), (0, 0)], 1, 3);
}

#[test]
fn the_body_needs_eight_times_the_length_of_the_press_offset() {
    check_drift(&[(22, 13), (27, 13), (0, 13), (0, 0)], 1, 3);
    check_drift(&[(26, 16), (32, 16), (0, 16), (0, 0)], 1, 3);
    check_drift(&[(0, 6), (0, 0), (12, 22), (24, 0)], 1, 2);
    check_drift(
        &[(14, 0), (20, 0), (9, 0), (0, 8), (0, 20), (8, 28), (20, 28)],
        1,
        1,
    );
}

#[test]
fn splitting_the_press_at_the_second_sample_keeps_the_real_turn() {
    check_drift(&[(0, 6), (0, 3), (0, 0), (15, 27), (30, 0)], 2, 2);
    for xs in [&[34, 37, 39, 40][..], &[34, 35, 36, 37, 38, 39, 40]] {
        let mut points: Vec<_> = xs.iter().map(|&x| (x, 20)).collect();
        points.extend([(39, 20), (38, 20), (0, 20), (0, 0)]);
        check_drift(&points, xs.len() - 1, 3);
        let repeated: Vec<_> = points.iter().flat_map(|&p| [p, p]).collect();
        check_drift(&repeated, 2 * (xs.len() - 1), 3);
    }
}

#[test]
fn the_new_retry_never_removes_a_deliberate_leg_or_repeated_turns() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for points in [
        // 主体不足偏移的八倍，或超过短笔的 64 px 上限。
        &[(22, 13), (27, 13), (0, 13), (0, 1)][..],
        &[(26, 16), (29, 16), (32, 16), (0, 16), (0, 1)],
        &[(26, 17), (32, 16), (0, 16), (0, 0)],
        &[(34, 20), (40, 20), (0, 20), (0, -5)],
        &[(33, 20), (40, 20), (0, 20), (0, 0)],
        // 采样间距内曾越过 6 px，或者反复进退。
        &[
            (34, 20),
            (37, 20),
            (40, 20),
            (41, 20),
            (40, 20),
            (0, 20),
            (0, 0),
        ],
        &[
            (34, 20),
            (37, 20),
            (40, 20),
            (39, 20),
            (40, 20),
            (0, 20),
            (0, 0),
        ],
        &[(34, 20), (40, 20), (37, 20), (39, 20), (0, 20), (0, 0)],
        &[
            (34, 20),
            (37, 20),
            (40, 20),
            (37, 20),
            (39, 20),
            (0, 20),
            (0, 0),
        ],
        &[(34, 20), (40, 20), (0, 20), (0, 0), (0, 4)],
    ] {
        let trace = recorded(points);
        assert_eq!(trace.correction(), None, "{points:?}");
        check_release_packets(middle_engine(templates), points, &[]);
    }
}
