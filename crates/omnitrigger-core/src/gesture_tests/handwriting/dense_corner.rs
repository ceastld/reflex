use super::*;

#[test]
fn intermediate_pixels_preserve_the_same_corner_and_saved_binding() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let check = |sparse: &[(i32, i32)], dense: &[(i32, i32)]| {
        let full = GestureShape::from_polyline(sparse).unwrap();
        let mut trace = GestureTrace::new(dense[0]);
        for &point in &dense[1..] {
            trace.push(point);
        }
        assert_eq!(trace.shape().unwrap(), full);
        check_release_packets(middle_engine([back]), sparse, &[1]);
        check_release_packets(middle_engine([back]), dense, &[1]);
        check_release_packets(middle_engine([back, full]), dense, &[2]);
        check_unavailable_corner(dense);
    };
    check(
        &[(24, 12), (12, 14), (10, 10), (0, 12), (0, 0)],
        &[
            (24, 12),
            (12, 14),
            (12, 13),
            (12, 13),
            (10, 10),
            (0, 12),
            (0, 0),
        ],
    );
    check(
        &[(24, 12), (0, 12), (-2, 7), (2, 6), (0, 0)],
        &[(24, 12), (0, 12), (-2, 7), (-1, 7), (2, 6), (0, 0)],
    );
    // 采样点从 (2, 12) 推到真实拐点，之前的两步仍属于横段。
    check(
        &[(24, 12), (12, 14), (10, 10), (5, 12), (0, 12), (0, 0)],
        &[
            (24, 12),
            (12, 14),
            (10, 10),
            (5, 12),
            (2, 12),
            (1, 12),
            (0, 12),
            (0, 0),
        ],
    );
}

#[test]
fn pixel_by_pixel_rounding_preserves_a_minimum_length_corner() {
    let points: [(i32, i32); 5] = [(22, 10), (10, 12), (8, 8), (0, 10), (0, 0)];
    let mut dense = vec![points[0]];
    for pair in points.windows(2) {
        let (x, y) = pair[0];
        let (dx, dy) = (pair[1].0 - x, pair[1].1 - y);
        let n = dx.abs().max(dy.abs());
        dense.extend((1..=n).map(|i| (x + dx * i / n, y + dy * i / n)));
    }
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    check_release_packets(middle_engine(templates), &points, &[3]);
    check_release_packets(middle_engine(templates), &dense, &[3]);
}

#[test]
fn consecutive_pixels_cannot_hide_a_side_step_or_return() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let mut points = vec![(21, 11), (10, 13), (9, 9), (0, 11), (0, 0)];
    for tail in [
        &[(1, 0), (2, 0), (2, -3)][..],
        &[(1, -2), (1, -1), (1, 0), (1, 1), (1, 2), (2, -3)],
    ] {
        points.truncate(5);
        points.extend_from_slice(tail);
        check_release_packets(middle_engine([back]), &points, &[]);
    }
}

#[test]
fn a_pause_requires_forward_motion_on_both_sides() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    for route in [
        &[(24, 12), (24, 13), (12, 14), (10, 10), (0, 12), (0, 0)][..],
        &[(24, 12), (12, 14), (10, 10), (0, 12), (0, 0), (1, 0)],
        &[
            (24, 12),
            (12, 14),
            (12, 13),
            (12, 12),
            (10, 10),
            (0, 12),
            (0, 0),
        ],
        &[(24, 12), (12, 14), (13, 13), (10, 10), (0, 12), (0, 0)],
        &[
            (24, 12),
            (12, 14),
            (10, 10),
            (0, 12),
            (0, 10),
            (-2, 10),
            (0, 0),
        ],
    ] {
        check_release_packets(middle_engine([back]), route, &[]);
    }
    // 大量微步不能让同一区间内的先后顺序回绕。
    let mut route = vec![(24, 12), (12, 14), (10, 10), (0, 12)];
    for _ in 0..300 {
        route.extend([(0, 11), (0, 12)]);
    }
    route.push((0, 0));
    check_release_packets(middle_engine([back]), &route, &[]);
}
