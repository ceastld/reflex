use super::*;

const BODY: &[(i32, i32)] = &[(20, 12), (0, 12), (0, 0)];

fn check_tail(tail: &[(i32, i32)], sampled: &[(i32, i32)], retry: bool) {
    let points = [BODY, tail].concat();
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    // 只复核松手动作，保存时保留原来的采样形状。
    let full = GestureShape::from_polyline(&[BODY, sampled].concat()).unwrap();
    assert_eq!(trace.shape(), Ok(full));
    assert_eq!(
        trace.release_variant(),
        retry.then(|| GestureShape::from_polyline(BODY).unwrap()),
        "{tail:?}"
    );
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    check_release_packets(middle_engine([templates[2], full]), &points, &[2]);
    if retry {
        check_release_packets(middle_engine(templates), &points, &[3]);
        check_unavailable_corner(&points);
    } else {
        check_release_packets(middle_engine(templates), &points, &[]);
    }
}

#[test]
fn steady_release_steps_tolerate_one_pixel_of_drift_and_duplicate_packets() {
    check_tail(&[(0, 1), (1, 2), (1, 2), (0, 3)], &[(0, 3)], true);
    check_tail(
        &[(0, 1), (0, 2), (1, 3), (1, 3), (0, 4), (0, 4)],
        &[(1, 3), (0, 4)],
        true,
    );
}

#[test]
fn a_drifting_retrace_also_preserves_paste_and_a_dedicated_tail_binding() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let base = [(0, 0), (8, 14), (16, 0)];
    for x in [15, 17] {
        let mut trace = GestureTrace::new(base[0]);
        let packets = [&base[..], &[(16, 1), (x, 2), (16, 3)]].concat();
        for &point in &packets[1..] {
            trace.push(point);
        }
        let full = trace.shape().unwrap();
        assert!(templates[1].match_score(&full) < GESTURE_ACCEPT);
        assert_eq!(
            trace.release_variant(),
            GestureShape::from_polyline(&base).ok()
        );
        check_release_packets(middle_engine(templates), &packets, &[2]);
        check_release_packets(middle_engine([templates[1], full]), &packets, &[2]);
    }
}

#[test]
fn only_an_actual_step_before_the_turn_can_complete_the_minimum_length() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let body = [(22, 10), (0, 10), (0, 1)];
    // 0,0 未跨过采样间距。只有确实划到它再回拉的笔迹才满 32 px。
    for tail in [&[(0, 2), (0, 3)][..], &[(0, 2), (0, 3), (0, 4)]] {
        let short = [&body[..], tail].concat();
        let long = [&body[..], &[(0, 0), (0, 1)], tail].concat();
        let stroke = |points: &[(i32, i32)]| {
            let mut trace = GestureTrace::new(points[0]);
            for &point in &points[1..] {
                trace.push(point);
            }
            trace
        };
        assert_eq!(stroke(&long).shape(), stroke(&short).shape());
        assert_eq!(stroke(&short).release_variant(), None);
        assert!(stroke(&long).release_variant().is_some());
        check_release_packets(middle_engine([back]), &short, &[]);
        check_release_packets(middle_engine([back]), &long, &[1]);
    }
}

#[test]
fn raw_release_steps_reject_true_five_pixel_returns_and_overflow() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let prefix = [(20, 12), (0, 12), (0, 2), (0, 1), (0, 0)];
    let mut stroke = GestureTrace::new(prefix[0]);
    for &point in &prefix[1..] {
        stroke.push(point);
    }
    for y in 1..=4 {
        stroke.push((0, y));
    }
    assert_eq!(
        stroke.release_variant(),
        Some(GestureShape::from_polyline(BODY).unwrap())
    );
    stroke.push((0, 5));
    assert_eq!(stroke.release_variant(), None);
    check_release_packets(
        middle_engine([back]),
        &[(20, 12), (0, 12), (0, 1), (0, 0), (0, 5)],
        &[],
    );
}

#[test]
fn continuing_upward_keeps_the_entire_stroke() {
    let points = [BODY, &[(0, -1), (1, -2), (0, -3)]].concat();
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    assert_eq!(trace.release_variant(), None);
    assert_eq!(
        trace.shape(),
        GestureShape::from_polyline(&[BODY, &[(0, -3)]].concat())
    );
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    check_release_packets(middle_engine([back]), &points, &[1]);
}

#[test]
fn a_release_must_not_hide_a_hook_reversal_or_overshoot() {
    check_tail(&[(4, 0)], &[(4, 0)], false);
    check_tail(&[(0, 2), (2, 4)], &[(2, 4)], true);
    check_tail(&[(2, 0), (3, 2)], &[(3, 2)], false);
    check_tail(&[(1, 0), (2, 0), (3, 2)], &[(3, 2)], false);
    check_tail(&[(0, 2), (2, 2), (2, 4)], &[(2, 4)], false);
    check_tail(&[(0, 2), (0, -2), (0, 3)], &[(0, 3)], false);
    check_tail(
        &[(0, 1), (0, 2), (0, 3), (0, 5), (0, 4)],
        &[(0, 3), (0, 4)],
        false,
    );
}

#[test]
fn shifting_the_last_sample_to_the_corner_does_not_duplicate_it() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    for tip in [(3, 0), (3, 2)] {
        for points in [
            &[(20, 12), (0, 12), (0, 0), tip][..],
            &[(20, 12), (0, 12), (0, 1), (0, 0), tip],
            &[(20, 12), (0, 12), (0, 2), (0, 1), (0, 0), tip],
        ] {
            check_release_packets(middle_engine([back]), points, &[1]);
        }
    }
    check_release_packets(
        middle_engine([back]),
        &[(20, 12), (0, 12), (0, 2), (0, 1), (0, 0), (4, 0)],
        &[],
    );
}
