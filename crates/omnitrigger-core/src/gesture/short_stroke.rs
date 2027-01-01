//! 两个采样点之间的弦可能切掉弧线或转角。仅在常规采样太短时，
//! 用鼠标实际经过的轮廓点复核整笔的长度。
use super::{
    Bend, FIXED, GESTURE_MIN_LENGTH_PX, GestureShape, TRACE_SPACING_PX, follows_segment,
    path_length, turn,
};

// 接近 32 px 的轨迹即使按单像素台阶上报，也通常不超过 32 × √2 步。
const CAPACITY: usize = 48;

#[derive(Clone, Debug)]
pub(super) struct ShortStroke {
    relative: [(i8, i8); CAPACITY],
    len: usize,
}

impl ShortStroke {
    pub(super) fn new() -> Self {
        Self {
            relative: [(0, 0); CAPACITY],
            len: 1,
        }
    }

    pub(super) fn push(&mut self, (x, y): (i64, i64)) {
        if self.len == 0 {
            return;
        }
        // 只留起点附近的相对坐标。超出容量后整笔退出复核，不截取其中一段。
        if self.len == CAPACITY || x.abs().max(y.abs()) >= i64::from(GESTURE_MIN_LENGTH_PX) {
            self.len = 0;
            return;
        }
        self.relative[self.len] = (x as i8, y as i8);
        self.len += 1;
    }

    pub(super) fn shape(&self, started: bool) -> Option<GestureShape> {
        if self.len < 4 {
            return None;
        }
        let points = self.relative.map(|(x, y)| (i32::from(x), i32::from(y)));
        let points = &points[..self.len];
        if path_length(points) < i64::from(GESTURE_MIN_LENGTH_PX) * FIXED {
            return None;
        }
        if let Some(arc) = Self::arc(points) {
            return Some(arc);
        }
        // 起步半径内的点击仍只允许按紧凑弧线复核。
        if !started {
            return None;
        }
        // 两边不等长时，离首尾连线最远的点未必是转角。只检查两段净长
        // 之和最大的实际落点，尖点两侧不能原路折返，即使步长不同也一样。
        let path = |i: usize| [points[0], points[i], points[self.len - 1]];
        let pivot = (1..self.len - 1).max_by_key(|&i| path_length(&path(i)))?;
        let corner = points[pivot];
        if turn(points[pivot - 1], corner, points[pivot + 1]).1 == 0
            || !straight_leg(&points[..=pivot], corner)
            || !straight_leg(&points[pivot..], corner)
        {
            return None;
        }
        corner_shape(path(pivot))
    }

    fn arc(points: &[(i32, i32)]) -> Option<GestureShape> {
        if points.len() < 7 {
            return None;
        }
        let start = points[0];
        let tip = *points.last()?;
        let winding = points
            .iter()
            .map(|&p| turn(start, p, tip).1)
            .max_by_key(|cross| cross.abs())?
            .signum();
        if winding == 0 {
            return None;
        }
        // 按原始顺序保留朝同一侧转弯的凸链。共线点和向内偏移的点不增加长度。
        let mut indices = [0usize; CAPACITY];
        let mut n = 0;
        for (i, &p) in points.iter().enumerate() {
            while n >= 2 && turn(points[indices[n - 2]], points[indices[n - 1]], p).1 * winding <= 0
            {
                n -= 1;
            }
            indices[n] = i;
            n += 1;
        }
        if n < 7 {
            return None;
        }
        // 开口略斜时，沿切线的像素台阶可能刚好落在弦的另一侧。仅一端
        // 允许这样的短步，须偏离弦不足 1 px，且紧接着的轮廓点已回到弧侧。
        let at = |i: usize| points[indices[i]];
        let side = |p| turn(tip, start, p).1 * winding;
        let first = side(at(1)) <= 0;
        let last = side(at(n - 2)) <= 0;
        if first || last {
            let (a, b, c) = if first {
                (0, 1, 2)
            } else {
                (n - 1, n - 2, n - 3)
            };
            let (dot, cross, span) = turn(if first { tip } else { start }, at(a), at(b));
            if (first && last)
                || dot <= 0
                || cross.abs() >= span
                || turn(at(a), at(b), at(c)).2 >= TRACE_SPACING_PX
                || side(at(c)) <= 0
            {
                return None;
            }
        }
        let mut outline = [(0, 0); CAPACITY];
        for (p, &i) in outline.iter_mut().zip(&indices[..n]) {
            *p = points[i];
        }
        let outline = &outline[..n];
        // 轮廓本身也要足长，不能靠原始路径的像素台阶补足门槛。
        if path_length(outline) < i64::from(GESTURE_MIN_LENGTH_PX) * FIXED
            || outline.windows(3).any(|p| turn(p[0], p[1], p[2]).0 <= 0)
        {
            return None;
        }
        // 每个略过的原始点都须沿这一段前进，偏差不足一个物理像素。
        for edge in indices[..n].windows(2) {
            let (a, b) = (edge[0], edge[1]);
            if !follows_segment(points[a], &points[a + 1..b], points[b]) {
                return None;
            }
        }
        let shape = GestureShape::from_polyline(outline).ok()?;
        let arc = Bend::new(&shape)?;
        // 开口恰好占半幅且弧顶横跨整幅时，弦与弧顶围成的三角形只占
        // 外包框的四分之一。这里已核实凸轮廓和长度，仍要求开口至少半幅。
        (arc.area.abs() >= 600
            && (0..2).any(|axis| arc.arc_direction(axis) != 0)
            && arc.round_single_peak_with_min_ratio(250))
        .then_some(shape)
    }
}

// 主轴必须每步前进。仅在转角的一个采样间距内允许 1.5 px 的取整偏差，
// 其他落点与直边的偏差最多 1 px。
fn straight_leg(points: &[(i32, i32)], corner: (i32, i32)) -> bool {
    let start = points[0];
    let end = points[points.len() - 1];
    let horizontal = start.0.abs_diff(end.0) > start.1.abs_diff(end.1);
    let axis = |p: (i32, i32)| if horizontal { p.0 } else { p.1 };
    let direction = axis(end).cmp(&axis(start));
    let mut previous = 0;
    points.windows(2).all(|pair| {
        let p = pair[1];
        let (along, drift, span) = turn(end, start, p);
        let distance = p.0.abs_diff(corner.0).max(p.1.abs_diff(corner.1));
        let near = distance <= TRACE_SPACING_PX as u32;
        let forward = along < previous && axis(p).cmp(&axis(pair[0])) == direction;
        previous = along;
        forward && 2 * drift.abs() <= (2 + i64::from(near)) * span
    })
}

pub(super) fn corner_shape(path: [(i32, i32); 3]) -> Option<GestureShape> {
    let [origin, corner, tip] = path;
    let (dot, cross, _) = turn(origin, corner, tip);
    let first = path_length(&path[..=1]);
    let second = path_length(&path[1..]);
    // 短尾、原路回退和接近直线的移动不能补成折线。
    if cross.abs() <= dot
        || 2 * cross.abs() <= -dot
        || first + second < i64::from(GESTURE_MIN_LENGTH_PX) * FIXED
        || 4 * first.min(second) < first + second
    {
        return None;
    }
    // 斜边在两个轴上的位移都须超过一个采样间距。只有一边接近竖直或水平时，
    // 不把取整造成的偏移当成 V，也不把斜折线当成横竖直角。
    let diagonal = [origin, tip]
        .iter()
        .all(|p| p.0.abs_diff(corner.0).min(p.1.abs_diff(corner.1)) > TRACE_SPACING_PX as u32);
    let shape = GestureShape::from_polyline(&path).ok()?;
    (diagonal || Bend::new(&shape)?.axis_corner().is_some()).then_some(shape)
}
