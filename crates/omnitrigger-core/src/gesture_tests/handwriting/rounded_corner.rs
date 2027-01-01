use super::*;

const ROUND: &[(i32, i32)] = &[(120, 16), (8, 16), (4, 15), (1, 12), (0, 8), (0, 0)];
const TILT: &[(i32, i32)] = &[(120, 11), (0, 16), (0, 0)];

#[test]
fn long_first_leg_can_slope_slightly_or_round_into_the_short_last_leg() {
    let templates = [COPY, PASTE, BACKSPACE].map(|p| GestureShape::from_polyline(p).unwrap());
    let back = templates[2];
    for points in [
        ROUND,
        TILT,
        &[(120, 21), (0, 16), (0, 0)],
        &[(120, 11), (8, 16), (4, 15), (1, 12), (0, 8), (0, 0)],
        &[(96, 12), (6, 12), (3, 11), (0, 8), (0, 0)],
        &[(140, 20), (6, 20), (2, 18), (0, 14), (0, 0)],
    ] {
        // 起笔、转折和松手坐标不变。完整轨迹优先，包括直线及应用专用的绑定。
        let full = GestureShape::from_polyline(points).unwrap();
        assert!(back.match_score(&full) < GESTURE_ACCEPT);
        check_release_packets(middle_engine(templates), points, &[3]);
        check_release_packets(middle_engine([back, full]), points, &[2]);
        check_release_packets(middle_engine([shape(&[Left]), back]), points, &[1]);
        check_unavailable_corner(points);
    }
}

#[test]
fn a_rounded_transition_survives_single_pixel_and_two_pixel_updates() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let turn: &[(i32, i32)] = &[(112, 11), (8, 16), (2, 14), (0, 8), (0, 0)];
    let tight: &[(i32, i32)] = &[(96, 12), (6, 12), (3, 11), (0, 8), (0, 0)];
    for (path, spacing) in [(turn, 1), (tight, 2)] {
        let mut points = vec![path[0]];
        for pair in path.windows(2) {
            let ((x, y), (u, v)) = (pair[0], pair[1]);
            let n = ((x - u).abs().max((y - v).abs()) / spacing).max(1);
            for i in 1..=n {
                let lerp = |a, b| (a * (n - i) + b * i + n / 2) / n;
                points.push((lerp(x, u), lerp(y, v)));
            }
        }
        check_release_packets(middle_engine([back]), &points, &[1]);
        // 上挑中一像素的反向移动，即使处于采样间距内也要拒绝。
        points.insert(points.len() - 1, (0, spacing + 1));
        check_release_packets(middle_engine([back]), &points, &[]);
    }
}

#[test]
fn rounded_short_leg_preserves_orientation_and_exact_release_point() {
    let swapped: Vec<_> = ROUND.iter().map(|&(x, y)| (y, x)).collect();
    let up_left = GestureShape::from_polyline(&[(100, 200), (100, 0), (0, 0)]).unwrap();
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let translated: Vec<_> = ROUND
        .iter()
        .map(|&(x, y)| (i32::MIN + x, i32::MAX - 16 + y))
        .collect();
    for (points, id) in [(&swapped, 2), (&translated, 1)] {
        check_release_packets(middle_engine([back, up_left]), points, &[id]);
    }
}

#[test]
fn a_long_stroke_with_a_diagonal_tail_or_an_extra_turn_is_not_a_corner() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    for points in [
        &[(120, 16), (8, 16), (0, 0)][..],
        &[(120, 16), (8, 16), (6, 12), (4, 8), (2, 4), (0, 0)],
        &[(120, 16), (8, 16), (8, 8), (0, 8), (0, 0)],
        // 阶梯的横段略微上扬时，每个点都在上升，仍有第二次横划。
        &[(120, 16), (8, 16), (8, 9), (0, 7), (0, 0)],
        &[(120, 16), (8, 16), (7, 10), (1, 8), (0, 0)],
        &[(120, 16), (8, 16), (5, 13), (5, 8), (0, 7), (0, 0)],
        &[
            (120, 16),
            (8, 16),
            (4, 15),
            (1, 12),
            (0, 8),
            (0, 10),
            (0, 0),
        ],
        &[(120, 16), (8, 16), (4, 15), (1, 12), (0, 8), (0, 0), (0, 3)],
        &[(120, 7), (0, 16), (0, 0)],
        &[(96, 11), (6, 11), (3, 10), (0, 7), (0, 0)],
        &[(100, 12), (6, 12), (3, 11), (0, 8), (0, 0)],
    ] {
        check_release_packets(middle_engine([back]), points, &[]);
    }
}
