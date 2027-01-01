//! 弧线取样时，两个相邻采样点之间的弦可能比实际画出的弧短。
//! 仅在常规采样太短时，用鼠标实际经过的轮廓点复核长度。
use super::{Bend, FIXED, GESTURE_MIN_LENGTH_PX, GestureShape, follows_segment, path_length, turn};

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
        // 至少六段，不接受折角、折返或绕过开口再回到端点。
        if n < 7
            || turn(tip, start, points[indices[1]]).1 * winding <= 0
            || turn(points[indices[n - 2]], tip, start).1 * winding <= 0
        {
            return None;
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
        (arc.area.abs() >= 600
            && arc.round_single_peak()
            && (0..2).any(|axis| arc.arc_direction(axis) != 0))
        .then_some(shape)
    }
}
