//! 弧线取样时，两个相邻采样点之间的弦可能比实际画出的弧短。
//! 仅在常规采样太短时，用鼠标实际经过的轮廓点复核长度。
use super::{
    Bend, FIXED, GESTURE_MIN_LENGTH_PX, GestureShape, TRACE_SPACING_PX, follows_segment,
    path_length, turn,
};

// 接近 32 px 的弧线即使按单像素台阶上报，也通常不超过 32 × √2 步。
const CAPACITY: usize = 48;

#[derive(Clone, Debug)]
pub(super) struct ShortArc {
    relative: [(i8, i8); CAPACITY],
    len: usize,
}

impl ShortArc {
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

    pub(super) fn shape(&self) -> Option<GestureShape> {
        if self.len < 7 {
            return None;
        }
        let points = self.relative.map(|(x, y)| (i32::from(x), i32::from(y)));
        let points = &points[..self.len];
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
        // 原始路径和轮廓分别按定点长度核对，不让取整差异补足门槛。
        let minimum = i64::from(GESTURE_MIN_LENGTH_PX) * FIXED;
        if path_length(outline) < minimum
            || path_length(points) < minimum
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
