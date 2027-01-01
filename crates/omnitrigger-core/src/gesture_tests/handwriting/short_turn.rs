use super::*;

fn packets(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &p in &points[1..] {
        trace.push(p);
    }
    trace
}

const LEFT_UP: &[(i32, i32)] = &[(22, 11), (2, 10), (0, 10), (0, 9), (0, 0)];
const SMALL_V: &[(i32, i32)] = &[(0, 0), (6, 13), (8, 14), (10, 12), (16, 0)];

#[test]
fn a_pixel_after_the_turn_cannot_displace_the_real_corner() {
    let dense: Vec<_> = (0..=20)
        .rev()
        .map(|x| (x, 12 + (x + 5) / 10))
        .chain((0..12).rev().map(|y| (0, y)))
        .collect();
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for points in [
        LEFT_UP,
        &[(22, 11), (2, 10), (0, 10), (0, 9), (0, 8), (0, 7), (0, 0)],
        &[(22, 10), (2, 11), (0, 10), (0, 0)],
        &dense,
    ] {
        assert!(packets(points).started());
        check_release_packets(middle_engine(templates), points, &[3]);
    }
}

#[test]
fn small_v_keeps_the_observed_tip_across_different_packet_intervals() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for points in [
        SMALL_V,
        &[(0, 0), (6, 12), (8, 14), (10, 13), (16, 0)],
        &[
            (0, 0),
            (2, 4),
            (4, 8),
            (6, 13),
            (8, 14),
            (10, 12),
            (12, 8),
            (14, 4),
            (16, 0),
        ],
    ] {
        check_release_packets(middle_engine(templates), points, &[2]);
        let shifted: Vec<_> = points
            .iter()
            .map(|(x, y)| (i32::MIN + x, i32::MAX - 14 + y))
            .collect();
        check_release_packets(middle_engine(templates), &shifted, &[2]);
        assert_eq!(packets(points).shape(), packets(&shifted).shape());
    }
}

#[test]
fn recovered_turns_keep_their_direction_and_ignore_repeated_positions() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for (points, id) in [(LEFT_UP, 3), (SMALL_V, 2)] {
        let saved = packets(points).shape().unwrap();
        let repeated: Vec<_> = points.iter().copied().flat_map(|p| [p, p]).collect();
        assert_eq!(packets(&repeated).shape(), Ok(saved));
        check_release_packets(middle_engine(templates), &repeated, &[id]);
        let inverted: Vec<_> = points.iter().map(|&(x, y)| (x, -y)).collect();
        let other = packets(&inverted).shape().unwrap();
        check_release_packets(middle_engine(templates), &inverted, &[]);
        check_release_packets(middle_engine([saved, other]), &inverted, &[2]);
    }
}

#[test]
fn no_length_from_an_unobserved_tip_a_fold_or_a_shortcut_across_wobble() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    for points in [
        &[(22, 11), (2, 10), (0, 9), (0, 0)][..],
        &[(22, 11), (2, 10), (0, 10), (0, 9), (0, 10), (0, 9), (0, 0)],
        &[(21, 10), (0, 10), (-1, 10), (0, 10), (0, 0)],
        &[(0, 0), (5, 10), (8, 13), (8, 14), (8, 12), (16, 0)],
        &[(0, 0), (5, 15), (5, 16), (5, 15), (10, 0)],
        &[(0, 0), (6, 13), (8, 14), (10, 12), (16, 1)],
        &[(0, 0), (6, 13), (8, 14), (10, 12), (15, 0)],
        &[
            (0, 0),
            (6, 13),
            (8, 14),
            (7, 13),
            (8, 14),
            (10, 12),
            (16, 0),
        ],
    ] {
        assert_eq!(
            packets(points).shape(),
            Err(GestureShapeError::TooShort),
            "{points:?}"
        );
        check_release_packets(middle_engine(templates), points, &[]);
    }
}
