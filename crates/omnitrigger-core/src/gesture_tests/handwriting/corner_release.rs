use super::*;

const BODY: [(i32, i32); 5] = [(24, 12), (12, 14), (10, 10), (0, 12), (0, 0)];

fn packets(points: &[(i32, i32)]) -> GestureTrace {
    let mut trace = GestureTrace::new(points[0]);
    for &point in &points[1..] {
        trace.push(point);
    }
    trace
}

#[test]
fn a_brief_release_after_a_wobbly_corner_preserves_saved_strokes() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let body = packets(&BODY).shape().unwrap();
    check_release_packets(middle_engine([back]), &BODY, &[1]);
    for distance in 1..=4 {
        for dense in [false, true] {
            let mut points = BODY.to_vec();
            if dense {
                points.extend((1..=distance).map(|y| (0, y)));
            }
            // 稀疏时仅松手包回拉。密集时松手包重复最后一个坐标。
            points.push((0, distance));
            let trace = packets(&points);
            let full = trace.shape().unwrap();
            assert!(back.match_score(&full) < GESTURE_ACCEPT);
            check_release_packets(middle_engine([back]), &points, &[1]);
            check_release_packets(middle_engine([back, full]), &points, &[2]);
            check_unavailable_corner(&points);

            // 原有松手复核可以还原主体时，单独保存的主体仍优先于普通直角。
            if distance >= 3 {
                assert_eq!(trace.release_variant(), Some(body));
                check_release_packets(middle_engine([back, body]), &points, &[2]);
            }
        }
    }
}

#[test]
fn a_transposed_release_keeps_the_vertical_first_binding() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    let up_left = GestureShape::from_polyline(&[(100, 200), (100, 0), (0, 0)]).unwrap();
    let mut points = BODY.map(|(x, y)| (y, x)).to_vec();
    points.extend([(1, 0), (2, 0), (3, 0), (4, 0), (4, 0)]);
    check_release_packets(middle_engine([back, up_left]), &points, &[2]);
}

#[test]
fn release_cannot_hide_an_earlier_reversal_a_hook_or_a_short_body() {
    let back = GestureShape::from_polyline(BACKSPACE).unwrap();
    // (0, 8) 在采样间距内，不能因为末尾又回拉一次而漏掉中途折返。
    let mut folded = BODY[..4].to_vec();
    folded.extend([(0, 7), (0, 8), (0, 0), (0, 3)]);
    check_release_packets(middle_engine([back]), &folded, &[]);
    for tail in [
        &[(4, 0)][..],
        &[(2, 0), (2, 1), (2, 3)],
        &[(0, 2), (2, 2), (2, 4)],
        &[(0, 3), (0, 5), (0, 4)],
    ] {
        let points = [&BODY[..], tail].concat();
        check_release_packets(middle_engine([back]), &points, &[]);
    }
    let short = [(21, 10), (12, 12), (9, 8), (0, 10), (0, 0), (0, 3)];
    check_release_packets(middle_engine([back]), &short, &[]);
}
