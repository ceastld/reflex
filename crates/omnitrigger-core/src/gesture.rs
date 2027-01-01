//! 鼠标手势的形状模板与相似度匹配。
//!
//! 一个手势是一条带方向的轨迹：沿路径等距取 [`GESTURE_SHAPE_POINTS`] 个点，平移到外包框中心并
//! 等比缩放到固定大小，得到与位置、大小无关的形状模板（不做旋转归一化，方向不同就是不同的
//! 手势）。松开时把所画轨迹化为同样的形状，逐点比较距离，对有转弯的手势再比较局部轨迹，
//! 由引擎取最高分；分数接近的候选交给界面让用户选择。
//!
//! 全部运算为整数，结果只取决于输入坐标；轨迹缓冲为固定容量，移动时只做有界工作量，
//! 可在 Hook 同步路径中调用，也可供界面录制复用同一规则。

use std::fmt;

mod short_stroke;

/// 从按下点位移达到此距离（物理像素）后立即认领手势。紧凑弧线只在松开时复核。
pub const GESTURE_START_PX: u32 = 12;
/// 按下后严格小于此时长内未达到起始位移时，放弃手势并交还原按压。
pub const GESTURE_START_MS: u32 = 500;
/// 形状模板的采样点数。
pub const GESTURE_SHAPE_POINTS: usize = 32;
/// 轨迹总长（物理像素）不足此值时不构成手势。
pub const GESTURE_MIN_LENGTH_PX: u32 = 32;
/// 相似度（千分比）达到此值才算匹配。
pub const GESTURE_ACCEPT: u16 = 700;
/// 与最高分相差不超过此值的其他候选视为难以区分，需要用户选择。
pub const GESTURE_CLOSE_MARGIN: u16 = 60;
/// 同形判重的最低相似度。是否同形由 [`GestureShape::same_template`] 统一判断。
pub const GESTURE_DUPLICATE: u16 = 900;
/// 一次选择最多列出的候选数。
pub const MAX_GESTURE_CHOICES: usize = 4;

/// 归一化坐标的半边长：较长一边恰好占满 `-EXTENT..=EXTENT`。
const EXTENT: i64 = 1000;
/// 重采样时的定点倍率，避免短线段的长度被整数开方抹平。
const FIXED: i64 = 256;
/// 轨迹缓冲容量；写满时隔点抽稀并把采样间距加倍。
const TRACE_POINTS: usize = 128;
/// 轨迹缓冲的初始采样间距（物理像素）。
const TRACE_SPACING_PX: i64 = 3;
/// 单个坐标差的限幅：远大于任何屏幕，又保证平方与乘积不溢出。
const DELTA_LIMIT: i64 = 1 << 20;

/// 屏幕坐标中的方向，y 轴向下；用于以方向序列简写折线形状。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum GestureDirection {
    Up,
    Down,
    Left,
    Right,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
}

impl GestureDirection {
    pub const ALL: [Self; 8] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::UpLeft,
        Self::UpRight,
        Self::DownLeft,
        Self::DownRight,
    ];

    /// 配置文件中使用的稳定名称。
    pub fn token(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
            Self::UpLeft => "up_left",
            Self::UpRight => "up_right",
            Self::DownLeft => "down_left",
            Self::DownRight => "down_right",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|direction| direction.token() == token)
    }

    fn vector(self) -> (i32, i32) {
        match self {
            Self::Up => (0, -1),
            Self::Down => (0, 1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::UpLeft => (-1, -1),
            Self::UpRight => (1, -1),
            Self::DownLeft => (-1, 1),
            Self::DownRight => (1, 1),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GestureShapeError {
    /// 少于两个点，或所有点重合。
    Empty,
    /// 轨迹总长不足 [`GESTURE_MIN_LENGTH_PX`]。
    TooShort,
    /// 方向序列中相邻两步相同；连续同向只是更长的一笔。
    RepeatedStep { index: usize },
}

impl fmt::Display for GestureShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("手势至少需要两个不重合的点。"),
            Self::TooShort => write!(
                f,
                "手势太短，请至少画出 {GESTURE_MIN_LENGTH_PX} 像素的轨迹。"
            ),
            Self::RepeatedStep { index } => write!(
                f,
                "手势第 {} 步与上一步方向相同；连续同向只是更长的一笔，请删除重复方向。",
                index + 1
            ),
        }
    }
}

impl std::error::Error for GestureShapeError {}

/// 仅凭距离无法区分的形状差异。方向均相对于模板描述实际画出的轨迹。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GestureMismatch {
    ExtraTurn,
    MissingTurn,
    TooRound,
    TooSharp,
    GapTooSmall,
    GapTooLarge,
    DifferentEndpoints,
}

/// 仅本次绘制保留的收笔信息。采样间距内的两次转向可能与一次斜移得到相同的形状。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GestureEnding {
    #[default]
    Normal,
    Hook,
}

impl GestureEnding {
    /// 比较整笔，已有的同形模板和带折返的画法仍按原分数参与匹配。
    pub fn compare(
        self,
        template: &GestureShape,
        drawn: &GestureShape,
    ) -> Result<u16, GestureMismatch> {
        let score = template.compare_stroke(drawn)?;
        if self == Self::Hook
            && (GESTURE_ACCEPT..GESTURE_DUPLICATE).contains(&score)
            && template.turn_profile().is_some_and(|p| p.is_simple())
        {
            return Err(GestureMismatch::ExtraTurn);
        }
        Ok(score)
    }

    pub fn score(self, template: &GestureShape, drawn: &GestureShape) -> u16 {
        self.compare(template, drawn).unwrap_or(0)
    }
}

/// 归一化的手势形状：沿路径等距的 [`GESTURE_SHAPE_POINTS`] 个点，较长一边占满 ±1000。
#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub struct GestureShape {
    points: [(i16, i16); GESTURE_SHAPE_POINTS],
}

impl fmt::Debug for GestureShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (first, last) = (self.points[0], self.points[GESTURE_SHAPE_POINTS - 1]);
        write!(f, "GestureShape({first:?}..{last:?})")
    }
}

impl GestureShape {
    /// 由任意折线（至少两个不重合的点，任意坐标与点数）得到形状：等距重采样后归一化。
    pub fn from_polyline(points: &[(i32, i32)]) -> Result<Self, GestureShapeError> {
        Self::normalize(&resample(points).ok_or(GestureShapeError::Empty)?)
    }

    /// 由已有的采样点得到形状。恰好 [`GESTURE_SHAPE_POINTS`] 个点时不再重采样，
    /// 只做平移与缩放；对已归一化的形状是恒等变换，保存后再载入不会漂移。
    pub fn from_points(points: &[(i32, i32)]) -> Result<Self, GestureShapeError> {
        match <[(i32, i32); GESTURE_SHAPE_POINTS]>::try_from(points) {
            Ok(exact) => Self::normalize(&exact.map(|(x, y)| (i64::from(x), i64::from(y)))),
            Err(_) => Self::from_polyline(points),
        }
    }

    /// 由方向序列生成等长笔画的折线形状；相邻方向相同返回错误，不合并。
    pub fn from_directions(steps: &[GestureDirection]) -> Result<Self, GestureShapeError> {
        if let Some(index) = steps.windows(2).position(|pair| pair[0] == pair[1]) {
            return Err(GestureShapeError::RepeatedStep { index: index + 1 });
        }
        const STEP: i32 = 1000;
        const DIAGONAL: i32 = 707;
        let mut points = Vec::with_capacity(steps.len() + 1);
        let mut position = (0, 0);
        points.push(position);
        for step in steps {
            let (dx, dy) = step.vector();
            let unit = if dx != 0 && dy != 0 { DIAGONAL } else { STEP };
            position = (position.0 + dx * unit, position.1 + dy * unit);
            points.push(position);
        }
        Self::from_polyline(&points)
    }

    pub fn points(&self) -> &[(i16, i16); GESTURE_SHAPE_POINTS] {
        &self.points
    }

    /// 试画时核对起笔方向，保留原有采样点。正常匹配不会倒转轨迹。
    #[must_use]
    pub fn reversed(mut self) -> Self {
        self.points.reverse();
        self
    }

    /// 与另一形状的相似度（千分比）：对应点平均距离为 0 时是 1000，
    /// 达到归一化半边长（方向大致垂直）时降到 0。
    pub fn similarity(&self, other: &Self) -> u16 {
        let total: u64 = self
            .points
            .iter()
            .zip(&other.points)
            .map(|(a, b)| {
                let dx = i64::from(a.0) - i64::from(b.0);
                let dy = i64::from(a.1) - i64::from(b.1);
                ((dx * dx + dy * dy) as u64).isqrt()
            })
            .sum();
        let average = total / GESTURE_SHAPE_POINTS as u64;
        (EXTENT as u64).saturating_sub(average) as u16
    }

    /// 注册、同形覆盖和旧调用保护共用的判重规则，不用手写容差合并模板。
    pub fn same_template(&self, other: &Self) -> bool {
        let direct = self.similarity(other);
        direct >= GESTURE_DUPLICATE
            && self
                .score_with_similarity(other, direct, false)
                .unwrap_or(0)
                >= GESTURE_DUPLICATE
    }

    /// 仅按采样形状评分，允许手写时的宽高和倾斜变化。实际绘制还需核对 [`GestureEnding`]。
    pub fn match_score(&self, drawn: &Self) -> u16 {
        self.compare_stroke(drawn).unwrap_or(0)
    }

    fn matches_smoothed(&self, filtered: &Self) -> bool {
        // 降噪不靠宽高补偿凑分，且只复核简单手势。
        let direct = self.similarity(filtered);
        if direct < 750 || !self.turn_profile().is_some_and(|p| p.is_simple()) {
            return false;
        }
        let (Some(a), Some(b)) = (Bend::new(self), Bend::new(filtered)) else {
            return false;
        };
        let (Some(saved), Some(drawn)) = (a.chord_profile(), b.chord_profile()) else {
            return false;
        };
        if saved.ratio.abs_diff(drawn.ratio) > 120 {
            return false;
        }
        // 平滑会削掉尖端。V 或直角与首尾连线围成的三角形至多占外包框一半，
        // 仅在面积接近且仍是尖角时允许多一点偏差，避免把圆底也放宽。
        let narrow = saved.ratio >= 900
            && drawn.ratio >= 850
            && b.area.abs() <= 500
            && a.area.abs_diff(b.area) <= 120;
        let close = direct >= 800 && (saved.ratio < 900 || drawn.ratio >= 900);
        (close || narrow)
            && self
                .score_with_similarity(filtered, direct, false)
                .is_ok_and(|score| score >= GESTURE_ACCEPT)
    }

    /// 检查未越过起步半径的小弧线是否与模板同向且足够相似。
    /// 只在 [`GestureTrace::compact_candidate`] 返回整笔且完整匹配只有一个候选时使用。
    /// 不能只靠拉伸或倾斜补偿取代点击。
    pub fn matches_compact_arc(&self, drawn: &Self) -> bool {
        if self.similarity(drawn) < GESTURE_ACCEPT + GESTURE_CLOSE_MARGIN {
            return false;
        }
        let (Some(template), Some(arc)) = (Bend::new(self), Bend::new(drawn)) else {
            return false;
        };
        template.same_open_arc(&arc) && arc.round_single_peak()
    }

    /// 返回形状评分，保留因形状差异被判零的原因。
    /// 得分仍需与 [`GESTURE_ACCEPT`] 比较。
    pub fn compare_stroke(&self, drawn: &Self) -> Result<u16, GestureMismatch> {
        self.score_with_similarity(drawn, self.similarity(drawn), false)
    }

    /// 松手后复核偏移时只和有明确转折的模板比较，避免把短折线改派给直线。
    pub fn release_score(&self, variant: &Self) -> u16 {
        if self.turn_profile().is_none() {
            return 0;
        }
        self.match_score(variant)
    }

    fn score_with_similarity(
        &self,
        drawn: &Self,
        direct: u16,
        small_jitter: bool,
    ) -> Result<u16, GestureMismatch> {
        if !(100..1000).contains(&direct) {
            return Ok(direct);
        }
        let score = self.bend_score(drawn, direct)?;
        // 逐点距离和宽高补偿都可能略过额外的折返。只复核可能派发的候选。
        if score >= GESTURE_ACCEPT
            && let (Some(a), Some(b)) = (self.turn_profile(), drawn.turn_profile())
        {
            if a.has_extra_turn(&b) || a.has_inner_turn(&b) {
                return Err(GestureMismatch::MissingTurn);
            }
            if b.has_extra_turn(&a) || (!small_jitter && b.has_inner_turn(&a)) {
                return Err(GestureMismatch::ExtraTurn);
            }
        }
        Ok(score)
    }

    fn bend_score(&self, drawn: &Self, direct: u16) -> Result<u16, GestureMismatch> {
        // 分差恰好等于候选间距也会询问。补偿不能干扰达到判重线的直接命中。
        const LIMIT: u16 = GESTURE_DUPLICATE - GESTURE_CLOSE_MARGIN - 1;
        let (Some(a), Some(b)) = (Bend::new(self), Bend::new(drawn)) else {
            return Ok(direct);
        };
        // 近闭环与明显开口的轨迹即使逐点很像，也不应判为同一画法。
        if b.nearly_closed() && a.clearly_open() {
            return Err(GestureMismatch::GapTooSmall);
        }
        if a.nearly_closed() && b.clearly_open() {
            return Err(GestureMismatch::GapTooLarge);
        }
        let open_arcs = direct < LIMIT && a.same_open_arc(&b);
        // 即使多数采样点贴近，末段明显折返的弧线也不能触发横穿整幅的折线。
        if direct < LIMIT && !open_arcs && a.opposite_endings(&b) {
            return Err(GestureMismatch::DifferentEndpoints);
        }
        if a.area.signum() != b.area.signum() {
            return Ok(direct);
        }
        let area_diff = a.area.abs_diff(b.area);
        // 双向比较避免某段被单方面略过。面积差限制圆弧与尖角互相借分，
        // 同时保留一份原始比例得分，使更接近原模板的轨迹优先。
        let mut score = direct;
        if direct < LIMIT && area_diff <= 250 && a.same_travel(&b) {
            score = direct.max(a.scaled_score(&b, direct, area_diff).min(LIMIT));
        }
        // 仅对仍未命中、整体轮廓有一定相似度的轨迹复核。
        if score < GESTURE_ACCEPT && direct >= 300 {
            score = score.max(a.chord_score(&b, direct));
            // 只补救仍未匹配的开口弧线，已有候选保留原得分和排序。
            if score < GESTURE_ACCEPT && open_arcs && area_diff <= 250 && !a.same_travel(&b) {
                let limit = GESTURE_ACCEPT + GESTURE_CLOSE_MARGIN / 2;
                score = score.max(a.scaled_score(&b, direct, area_diff).min(limit));
            }
        }
        // 窄 U 和窄 V 的逐点相似度可能超过判重线。补偿后才达标的也要核实转角。
        if score >= GESTURE_ACCEPT
            && let Some(reason) = a.tip_mismatch(&b)
        {
            return Err(reason);
        }
        Ok(score)
    }

    /// 以首尾连线为弦，叉积表示各点到弦的有向距离乘以弦长。
    fn chord_offsets(&self) -> [i32; GESTURE_SHAPE_POINTS] {
        let (x, y) = self.points[0];
        let (u, v) = self.points[GESTURE_SHAPE_POINTS - 1];
        let (dx, dy) = (i32::from(u - x), i32::from(v - y));
        self.points
            .map(|(p, q)| i32::from(p - x) * dy - i32::from(q - y) * dx)
    }

    fn turn_profile(&self) -> Option<TurnProfile> {
        let (x, y) = self.points[0];
        let (u, v) = self.points[GESTURE_SHAPE_POINTS - 1];
        let (dx, dy) = (i32::from(u - x), i32::from(v - y));
        let span = dx.abs().max(dy.abs());
        // 接近闭环时弦的方向不稳定，接近直线时主拐点不稳定。
        if span < 400 {
            return None;
        }
        let offsets = self.chord_offsets();
        let (pivot, &peak) = offsets.iter().enumerate().max_by_key(|(_, d)| d.abs())?;
        if peak.abs() < 300 * span {
            return None;
        }

        // 从两端分别向主拐点扫描。V 的高度大致递增，W 会先下降再升高。
        // 取离开此前最高点的最大落差，避免累计零碎的手抖。
        let heights = offsets.map(|offset| offset * peak.signum());
        let before = largest_drop(heights[..pivot].iter().copied());
        let after = largest_drop(heights[pivot + 1..].iter().rev().copied());
        // 单独检查中段。两端各留四个采样点，避免把按下或松手的小偏移当作第二个转折。
        const EDGE: usize = 4;
        let inward = largest_drop(heights[..pivot].iter().skip(EDGE).map(|h| (*h).max(0)));
        let outward = largest_drop(
            heights[pivot + 1..]
                .iter()
                .rev()
                .skip(EDGE)
                .map(|h| (*h).max(0)),
        );
        // 沿弦的进度只算两端之间的部分。C 可能先越过起点或绕过终点再收笔。
        let chord = dx * dx + dy * dy;
        let backward = largest_drop(
            self.points[EDGE..GESTURE_SHAPE_POINTS - EDGE]
                .iter()
                .map(|&(p, q)| (i32::from(p - x) * dx + i32::from(q - y) * dy).clamp(0, chord)),
        );
        let mut width = 0;
        let mut height = 0;
        let along = largest_drop(self.points.iter().map(|&(p, q)| {
            width = width.max(i32::from(p).abs());
            height = height.max(i32::from(q).abs());
            i32::from(p - x) * dx + i32::from(q - y) * dy
        }));
        Some(TurnProfile {
            peak: peak / span,
            across: before.max(after) / span,
            inner: inward.max(outward).max(backward) / span,
            along: along / span,
            crosses_both: dx.abs() * 5 >= width * 8 && dy.abs() * 5 >= height * 8,
        })
    }

    fn normalize(points: &[(i64, i64); GESTURE_SHAPE_POINTS]) -> Result<Self, GestureShapeError> {
        let (mut left, mut top, mut right, mut bottom) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for &(x, y) in points {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        let span = (right - left).max(bottom - top);
        if span <= 0 {
            return Err(GestureShapeError::Empty);
        }
        // 以外包框中心为原点、较长一边为 2×EXTENT；四舍五入到整数坐标。
        let scale = |value: i64, low: i64, high: i64| {
            let doubled = (2 * value - low - high) * EXTENT;
            let rounded = if doubled >= 0 {
                (doubled + span / 2) / span
            } else {
                (doubled - span / 2) / span
            };
            rounded.clamp(-EXTENT, EXTENT) as i16
        };
        Ok(Self {
            points: points.map(|(x, y)| (scale(x, left, right), scale(y, top, bottom))),
        })
    }
}

fn largest_drop(values: impl Iterator<Item = i32>) -> i32 {
    let mut high = 0;
    let mut drop = 0;
    for value in values {
        high = high.max(value);
        drop = drop.max(high - value);
    }
    drop
}

/// 叉积和点积都除以弦的最大轴向跨度，与归一化坐标使用相同单位。
struct TurnProfile {
    peak: i32,
    across: i32,
    inner: i32,
    along: i32,
    crosses_both: bool,
}

impl TurnProfile {
    fn is_simple(&self) -> bool {
        self.across <= 100 && self.inner <= 100
    }

    fn inner_turn(&self) -> bool {
        // 回拉至少占归一化长边的 6%，并达到主拐点高度的十二分之一。
        self.inner >= 120 && 12 * self.inner >= self.peak.abs()
    }

    // 另一笔也有明显回拉时保留原评分，允许同种多折手势有手写偏差。
    fn has_inner_turn(&self, simple: &Self) -> bool {
        simple.is_simple() && self.inner_turn()
    }

    fn secondary_peak(&self) -> bool {
        self.across >= 160 && 5 * self.across >= self.peak.abs()
    }

    fn retraced(&self) -> bool {
        self.along >= 250
    }

    fn has_reversal(&self) -> bool {
        self.inner_turn() || self.secondary_peak() || self.retraced()
    }

    fn has_extra_turn(&self, simple: &Self) -> bool {
        // 只分开一笔明显折返、另一笔平顺的情况，保留两条多折轨迹之间的容差。
        const SMALL: i32 = 100;
        if simple.across > SMALL {
            return false;
        }
        // 横向折返须达到主拐点高度的两成。折到弦的另一侧成为主峰时也算。
        let flipped = self.across > SMALL && self.peak.signum() != simple.peak.signum();
        // 先左后上等沿两轴都跨过八成的手势，还要检查沿弦后退的第三段。
        let retraced = simple.crosses_both && simple.along <= SMALL && self.retraced();
        self.secondary_peak() || flipped || retraced
    }
}

/// 仅用于有明显转弯的手写轨迹。沿用采样顺序和坐标轴，不做旋转、镜像或倒序。
struct Bend<'a> {
    original: &'a GestureShape,
    twice_area: i64,
    points: [(i16, i16); GESTURE_SHAPE_POINTS],
    // 拉伸前各轴的首尾位移和未跨过的长度，保留主轴与小幅抖动的区别。
    travel: [(i32, i32); 2],
    // 首尾连线封闭后，有向面积占外包框面积的千分比。
    area: i32,
}

impl<'a> Bend<'a> {
    const MIN_CHORD_RATIO: i32 = 330;

    fn new(shape: &'a GestureShape) -> Option<Self> {
        let (mut width, mut height) = (0i32, 0i32);
        let mut twice_area = 0i64;
        let mut previous = shape.points[GESTURE_SHAPE_POINTS - 1];
        for &(x, y) in &shape.points {
            width = width.max(i32::from(x).abs());
            height = height.max(i32::from(y).abs());
            twice_area +=
                i64::from(previous.0) * i64::from(y) - i64::from(previous.1) * i64::from(x);
            previous = (x, y);
        }
        // 近直线、很薄的轨迹和正反拐弯互相抵消的形状沿用原评分。
        // 坐标已居中，半宽和半高不超过 1000，短轴最多放大四倍。
        if twice_area.abs() < 500_000 || width.min(height) < 150 {
            return None;
        }
        let scale = |v: i16, half: i32| (i32::from(v) * 1000 / half.max(250)) as i16;
        let (x, y) = shape.points[0];
        let (u, v) = shape.points[GESTURE_SHAPE_POINTS - 1];
        let dx = i32::from((x - u).abs());
        let dy = i32::from((y - v).abs());
        Some(Self {
            original: shape,
            twice_area,
            travel: [(dx, 2 * width - dx), (dy, 2 * height - dy)],
            points: shape
                .points
                .map(|(x, y)| (scale(x, width), scale(y, height))),
            area: (twice_area * 1000 / (8 * i64::from(width) * i64::from(height))) as i32,
        })
    }

    // 两轴分别按自身跨度比较。两轴开口都不超过三分之一视为近闭环，
    // 一轴开口达到一半才算明显，给两者之间的自然手写变化留出余量。
    fn nearly_closed(&self) -> bool {
        self.travel.iter().all(|&(gap, rest)| 2 * gap <= rest)
    }

    fn clearly_open(&self) -> bool {
        self.travel.iter().any(|&(gap, rest)| gap >= rest)
    }

    /// 只对同向、同轴的开口弧线放宽端点回缩限制。封闭面积至少占外包框
    /// 的六成，排除直角和尖角。主轴首尾相隔至少一半，另一轴只允许小幅错位。
    fn same_open_arc(&self, other: &Self) -> bool {
        self.area.signum() == other.area.signum()
            && self.area.abs().min(other.area.abs()) >= 600
            && (0..2).any(|axis| self.arc_direction(axis) * other.arc_direction(axis) > 0)
    }

    fn arc_direction(&self, axis: usize) -> i16 {
        let (gap, rest) = self.travel[axis];
        let (drift, back) = self.travel[1 - axis];
        if gap < rest || 2 * drift > back {
            return 0;
        }
        let (x, y) = self.original.points[0];
        let (u, v) = self.original.points[GESTURE_SHAPE_POINTS - 1];
        [u - x, v - y][axis].signum()
    }

    fn round_single_peak(&self) -> bool {
        self.round_single_peak_with_min_ratio(Self::MIN_CHORD_RATIO)
    }

    fn round_single_peak_with_min_ratio(&self, min_ratio: i32) -> bool {
        self.chord_profile_with_min_ratio(min_ratio)
            .is_some_and(|profile| profile.ratio <= 750 && profile.single_peak().is_some())
    }

    // 圆弧两端略倾斜时，开口的投影不足一半，实际距离仍可能达到半幅。
    // 只在主轴开口达到 45% 且另一轴错位不超过三分之一时检查完整距离。
    fn tilted_arc(&self) -> Option<(usize, i16)> {
        let axis = (0..2).find(|&axis| {
            let (gap, rest) = self.travel[axis];
            let (drift, back) = self.travel[1 - axis];
            gap < rest && 11 * gap >= 9 * rest && 2 * drift <= back
        })?;
        let (x, y) = self.points[0];
        let (u, v) = self.points[GESTURE_SHAPE_POINTS - 1];
        let (dx, dy) = (i32::from(u - x), i32::from(v - y));
        if dx * dx + dy * dy < 1000 * 1000 || self.area.abs() < 650 {
            return None;
        }
        // 两轴按各自跨度缩放后，整笔须沿圆周同向前进。排除方框、内折和回钩。
        let on_arc = self.points.iter().all(|&(x, y)| {
            let (x, y) = (i32::from(x), i32::from(y));
            (750 * 750..=1200 * 1200).contains(&(x * x + y * y))
        });
        let forward = self.points.windows(2).all(|p| {
            let (x, y) = p[0];
            let (u, v) = p[1];
            (i32::from(x) * i32::from(v) - i32::from(y) * i32::from(u)) * self.area.signum() > 0
        });
        (on_arc && forward).then_some((axis, [u - x, v - y][axis].signum()))
    }

    /// 快速画开口弧时两端可能错开。沿开口方向分摊横向偏移，保留原来的轴和绕行方向。
    fn aligned_arc(&self) -> Option<GestureShape> {
        let axis = (0..2).find(|&axis| {
            let (gap, rest) = self.travel[axis];
            let (drift, back) = self.travel[1 - axis];
            // 开口跨过主轴八成。两端的错位介于另一轴的三分之一和三分之二。
            gap >= 4 * rest && 2 * drift > back && drift <= 2 * back
        })?;
        let profile = self.chord_profile()?;
        if !(540..=750).contains(&profile.ratio) {
            return None;
        }
        let pivot = profile.single_peak()?;
        let points = self
            .original
            .points
            .map(|(x, y)| [i32::from(x), i32::from(y)]);
        let start = points[0];
        let end = points[GESTURE_SHAPE_POINTS - 1];
        let side = 1 - axis;
        let span = end[axis] - start[axis];
        let offset = end[side] - start[side];
        // 先在原轨迹上检查回钩。对齐后再检查可能把收笔的折返抹掉。
        let progress = points
            .iter()
            .map(|p| (p[axis] - start[axis]) * span.signum());
        let inward = (points[pivot][side] - start[side]).signum();
        let depth = |p: &[i32; 2]| (p[side] - start[side]) * inward;
        if 12 * largest_drop(progress) > span.abs()
            || depth(&points[1]) <= 0
            || depth(&points[GESTURE_SHAPE_POINTS - 2]) <= depth(&end)
        {
            return None;
        }
        // 弧底最深的一成若占据全笔三分之一以上，更像一条平边。
        let (drift, back) = self.travel[side];
        let deepest = points.iter().map(depth).max()?;
        let flat = points
            .iter()
            .filter(|p| 10 * (deepest - depth(p)) < drift + back)
            .count();
        if 3 * flat > GESTURE_SHAPE_POINTS {
            return None;
        }
        // 主轴跨过至少八成，span 非零。归一化坐标之差至多 2000。
        let aligned = points.map(|mut p| {
            p[side] -= (p[axis] - start[axis]) * offset / span;
            (p[0], p[1])
        });
        GestureShape::from_polyline(&aligned).ok()
    }

    fn scaled_score(&self, other: &Self, direct: u16, area_diff: u32) -> u16 {
        let distance = (self.distance(other) + other.distance(self)) / 2 + area_diff / 3;
        let adjusted = 1000u32.saturating_sub(distance);
        ((5 * adjusted + u32::from(direct)) / 6) as u16
    }

    fn same_pointed_turn(&self, other: &Self) -> bool {
        self.area.signum() == other.area.signum()
            && (0..2).any(|axis| {
                let Some(a) = self.pointed_turn(axis) else {
                    return false;
                };
                let Some(b) = other.pointed_turn(axis) else {
                    return false;
                };
                // 只允许居中和偏斜的画法相互补偿，保留不同偏斜画法之间的区别。
                let centered = |p: i32| (250..=750).contains(&p.abs());
                a.signum() == b.signum() && a.abs_diff(b) <= 450 && centered(a) != centered(b)
            })
    }

    /// 主轴跨过整幅、另一轴折回的单个尖角。返回沿主轴的尖点位置（千分比），
    /// 符号表示该轴的行进方向。横向 V 与纵向尖括号共用此判定。
    fn pointed_turn(&self, axis: usize) -> Option<i32> {
        let (span, rest) = self.travel[axis];
        let (drift, back) = self.travel[1 - axis];
        if span < 9 * rest || 3 * drift > back || !(350..=590).contains(&self.area.abs()) {
            return None;
        }
        let profile = self.chord_profile()?;
        if profile.ratio < 900 {
            return None;
        }
        self.tip_position(axis, &profile)
    }

    // 一边较短的 V。两端相差超过高度的四分之一，短边仍须跨过一半以上。
    fn uneven_tip(&self, axis: usize) -> Option<i32> {
        let (span, rest) = self.travel[axis];
        let (drift, back) = self.travel[1 - axis];
        if span < 9 * rest
            || 3 * drift <= back
            || 8 * drift > 7 * back
            || !(300..=550).contains(&self.area.abs())
        {
            return None;
        }
        let profile = self.chord_profile()?;
        if profile.ratio < 850 {
            return None;
        }
        let tip = self.tip_position(axis, &profile)?;
        // 两端各看三个采样间隔，要求沿主轴至少走过 3%，另一轴走过 5%。
        // 在原比例下排除近乎直立的笔画。观察过长会混入紧跟着的斜段。
        const WINDOW: usize = 3;
        let edge = |i: usize| {
            let (x, y) = self.original.points[i];
            let (u, v) = self.original.points[i + WINDOW];
            let delta = [i32::from(u - x), i32::from(v - y)];
            let along = delta[axis] * tip.signum();
            let across = delta[1 - axis];
            if 6 * along < across.abs()
                || 100 * along < 3 * span
                || 20 * across.abs() < drift + back
            {
                return 0;
            }
            across.signum()
        };
        let direction = edge(0);
        if !(120..=880).contains(&tip.abs())
            || direction * edge(GESTURE_SHAPE_POINTS - 1 - WINDOW) >= 0
        {
            return None;
        }
        // 仅复核不等长的圆角。沿轨迹从最深点往两侧各退两个采样间隔，
        // 两侧都须抬升至少全高的 1/31，排除平底和略倾斜的平底。
        if profile.ratio < 900 {
            let depth = |i: usize| {
                let (x, y) = self.original.points[i];
                i32::from([x, y][1 - axis]) * direction
            };
            let deepest = (0..GESTURE_SHAPE_POINTS).max_by_key(|&i| depth(i))?;
            if deepest < 2 || deepest + 2 >= GESTURE_SHAPE_POINTS {
                return None;
            }
            let rise = depth(deepest) - depth(deepest - 2).max(depth(deepest + 2));
            if (GESTURE_SHAPE_POINTS as i32 - 1) * rise < drift + back {
                return None;
            }
        }
        Some(tip)
    }

    fn tip_position(&self, axis: usize, profile: &ChordProfile) -> Option<i32> {
        let (span, _) = self.travel[axis];
        let (drift, back) = self.travel[1 - axis];
        if profile.ratio > 1100 {
            return None;
        }
        let heights = &profile.heights;
        let (pivot, _) = heights.iter().enumerate().max_by_key(|(_, h)| *h)?;
        const LAST: usize = GESTURE_SHAPE_POINTS - 1;
        if pivot < 6
            || LAST - pivot < 6
            || largest_drop(heights[..pivot].iter().copied()) > 70
            || largest_drop(heights[pivot + 1..].iter().rev().copied()) > 70
        {
            return None;
        }
        let at = |i: usize| {
            let (x, y) = self.original.points[i];
            i32::from([x, y][axis])
        };
        let direction = (at(LAST) - at(0)).signum();
        let progress = |i| (at(i) - at(0)) * direction;
        // 不能只看尖点本身。等距采样可能把一条直立边的拐点向内挪动。
        // 离开尖点检查两边的前半段和接近拐点的位置，排除直立起笔和回钩。
        let slanted = |early, middle, late| {
            40 * middle >= span
                && 16 * late >= span
                && 20 * late >= drift + back
                && 25 * (late - early) >= span
        };
        let from_end = |i| span - progress(LAST - i);
        if !slanted(progress(2), progress(pivot / 2), progress(pivot - 2))
            || !slanted(
                from_end(2),
                from_end((LAST - pivot) / 2),
                from_end(LAST - pivot - 2),
            )
            || 25 * largest_drop((0..=LAST).map(progress)) > span
        {
            return None;
        }
        Some(direction * progress(pivot) * 1000 / span)
    }

    /// 单一直角的转折位置和两段方向。只认横竖各一段，保留方向和顺序。
    fn axis_corner(&self) -> Option<(usize, [GestureDirection; 2])> {
        // 两轴的首尾距离都要接近整幅，排除明显回钩和 V 形的折返。
        if self.travel.iter().any(|&(gap, rest)| gap < 6 * rest) {
            return None;
        }
        let profile = self.chord_profile()?;
        if !(900..=1100).contains(&profile.ratio) {
            return None;
        }
        let (pivot, _) = profile.heights.iter().enumerate().max_by_key(|(_, h)| *h)?;
        let points = &self.original.points;
        let first = axis_leg(&points[..=pivot])?;
        let second = axis_leg(&points[pivot..])?;
        let horizontal = |d| matches!(d, GestureDirection::Left | GestureDirection::Right);
        (horizontal(first) != horizontal(second)).then_some((pivot, [first, second]))
    }

    fn opposite_endings(&self, other: &Self) -> bool {
        // 以长边为基准。一条跨过九成以上，另一条在同一轴上折回超过三成。
        self.travel
            .into_iter()
            .zip(other.travel)
            .any(|((a, back_a), (b, back_b))| {
                (a > 1800 && back_b > 600) || (b > 1800 && back_a > 600)
            })
    }

    fn tip_mismatch(&self, other: &Self) -> Option<GestureMismatch> {
        // 两笔都沿同一轴跨过至少四分之三，在另一轴折回一半以上。
        // 横向的 C 与尖括号同理。普通的直角转向不在此处判别。
        let returns = |bend: &Self, axis: usize| {
            let (along, lost) = bend.travel[axis];
            let (drift, back) = bend.travel[1 - axis];
            along >= 3 * lost && back >= drift
        };
        if !(0..2).any(|axis| returns(self, axis) && returns(other, axis)) {
            return None;
        }
        // 小 U 底部的一次抖动能抬高峰值。此时只在封闭面积仍占外包框
        // 至少 65% 且只有一个峰时认作宽底。多峰的 W 仍交给折返检查。
        let round = |bend: &Self, profile: &ChordProfile| {
            profile.ratio <= 700
                || (profile.ratio <= 750
                    && bend.area.abs() >= 650
                    && profile.single_peak().is_some())
        };
        let a = self.chord_profile()?;
        let b = other.chord_profile()?;
        if a.ratio >= 900 && round(other, &b) {
            Some(GestureMismatch::TooRound)
        } else if b.ratio >= 900 && round(self, &a) {
            Some(GestureMismatch::TooSharp)
        } else {
            None
        }
    }

    fn same_travel(&self, other: &Self) -> bool {
        // 一条轨迹几乎横穿或纵穿整幅，另一条却明显折返时，不允许靠拉伸命中。
        // 在两条界线之间留有余量，避免末端小幅回拉影响判断。
        let travel = |path: &Self| {
            let (x, y) = path.points[0];
            let (u, v) = path.points[GESTURE_SHAPE_POINTS - 1];
            [(x - u).abs(), (y - v).abs()]
        };
        travel(self)
            .into_iter()
            .zip(travel(other))
            .all(|(a, b)| a.max(b) <= 1600 || a.min(b) >= 1300)
    }

    /// 以首尾连线为弦，比较整笔在弦的同一侧怎样弯曲。横笔倾斜或弧线两头
    /// 长短不一时，不会像按外包框拉伸那样放大短轴误差。
    fn chord_score(&self, other: &Self, direct: u16) -> u16 {
        // 首尾过近时不借弦方向加分，仍可用面积比例区分窄 U 和窄 V。
        if [self, other]
            .iter()
            .any(|s| s.travel[0].0.max(s.travel[1].0) < 700)
        {
            return 0;
        }
        // 在原始方向上检查起笔与收笔，用四段合计的位移减少单点抖动。
        const WINDOW: usize = 4;
        let edge = |bend: &Self, i: usize| {
            let (x, y) = bend.original.points[i];
            let (u, v) = bend.original.points[i + WINDOW];
            (i32::from(u - x), i32::from(v - y))
        };
        let mut slope = 0;
        let mut tilted = false;
        for i in [0, GESTURE_SHAPE_POINTS - 1 - WINDOW] {
            let (x, y) = edge(self, i);
            let (u, v) = edge(other, i);
            let cross = (x * v - y * u).abs();
            let dot = x * u + y * v;
            // 两端偏角的正切都须小于 1/2，尖角折线进一步限制为 1/4。
            if 2 * cross >= dot {
                return 0;
            }
            tilted |= 4 * cross >= dot;
            slope += (i64::from(cross) * 1000 / i64::from(dot)) as u32;
        }
        let (Some(a), Some(b)) = (self.chord_profile(), other.chord_profile()) else {
            return 0;
        };
        if (tilted && a.ratio.max(b.ratio) > 800) || a.ratio.abs_diff(b.ratio) > 160 {
            return 0;
        }
        let difference = a
            .heights
            .iter()
            .zip(b.heights)
            .map(|(x, y)| x.abs_diff(y))
            .sum::<u32>()
            / GESTURE_SHAPE_POINTS as u32;
        if difference > 150 {
            return 0;
        }
        let error = difference + slope / 6 + (1000 - u32::from(direct)) / 6;
        // 复核最多高出门槛半个候选间距，清晰命中的其他模板仍优先。
        (1000u32.saturating_sub(error) as u16).min(GESTURE_ACCEPT + GESTURE_CLOSE_MARGIN / 2)
    }

    fn chord_profile(&self) -> Option<ChordProfile> {
        self.chord_profile_with_min_ratio(Self::MIN_CHORD_RATIO)
    }

    fn chord_profile_with_min_ratio(&self, min_ratio: i32) -> Option<ChordProfile> {
        // 闭环、近直线和跨弦往返的多折线沿用原评分。
        let offsets = self.original.chord_offsets();
        let peak = *offsets.iter().max_by_key(|h| h.abs())?;
        if peak.abs() < 500_000 {
            return None;
        }
        // 最大三角形面积占整笔封闭面积的千分比。折线约为 1000，半椭圆约为 637。
        let ratio = (i64::from(peak) * 1000 / self.twice_area) as i32;
        if !(min_ratio..=1200).contains(&ratio) {
            return None;
        }
        let heights = offsets.map(|h| (i64::from(h) * 1000 / i64::from(peak)) as i32);
        if heights.iter().any(|&h| h < -80) {
            return None;
        }
        Some(ChordProfile { heights, ratio })
    }

    fn distance(&self, other: &Self) -> u32 {
        // 转角可能比模板提早或推迟。每个点只在相邻五个采样位置内寻找最近点。
        // 坐标差不超过 2000，32 项平方距离总和最多为 256_000_000。
        const RADIUS: usize = 5;
        let mut sum = 0u32;
        for (i, &(x, y)) in self.points.iter().enumerate() {
            let start = i.saturating_sub(RADIUS);
            let end = (i + RADIUS + 1).min(GESTURE_SHAPE_POINTS);
            let mut best = u32::MAX;
            for &(u, v) in &other.points[start..end] {
                let dx = i32::from(x - u);
                let dy = i32::from(y - v);
                best = best.min((dx * dx + dy * dy) as u32);
            }
            sum += best;
        }
        (sum / GESTURE_SHAPE_POINTS as u32).isqrt()
    }
}

/// 等距采样的直角边。至少占全笔的约五分之一，允许轻微倾斜和取整，不能有明显回拉。
fn axis_leg(points: &[(i16, i16)]) -> Option<GestureDirection> {
    use GestureDirection::{Down, Left, Right, Up};
    if points.len() < GESTURE_SHAPE_POINTS / 4 {
        return None;
    }
    let (x, y) = points[0];
    let delta = |&(u, v): &(i16, i16)| (i32::from(u - x), i32::from(v - y));
    let (dx, dy) = delta(points.last()?);
    let span = dx.abs().max(dy.abs());
    if span == 0 || 4 * dx.abs().min(dy.abs()) > span {
        return None;
    }
    // 沿整段方向单调前进。再用两步合计的方向排除中途拐弯，容许单点取整误差。
    let along = points.iter().map(delta).map(|(u, v)| dx * u + dy * v);
    if largest_drop(along) > 0
        || points.windows(3).any(|w| {
            let u = i32::from(w[2].0 - w[0].0);
            let v = i32::from(w[2].1 - w[0].1);
            (dx * v - dy * u).abs() >= dx * u + dy * v
        })
    {
        return None;
    }
    Some(if dx.abs() == span {
        if dx < 0 { Left } else { Right }
    } else if dy < 0 {
        Up
    } else {
        Down
    })
}

struct ChordProfile {
    heights: [i32; GESTURE_SHAPE_POINTS],
    ratio: i32,
}

impl ChordProfile {
    /// 到首尾连线的距离先增后减，容许峰高 7% 以内的抖动。
    fn single_peak(&self) -> Option<usize> {
        let h = &self.heights;
        let pivot = h.iter().position(|&v| v == 1000)?;
        (largest_drop(h[..pivot].iter().copied()) <= 70
            && largest_drop(h[pivot + 1..].iter().rev().copied()) <= 70)
            .then_some(pivot)
    }
}

fn clamp_delta(value: i64) -> i64 {
    value.clamp(-DELTA_LIMIT, DELTA_LIMIT)
}

/// 线段长度（定点）；坐标差先限幅，平方不会溢出。
fn segment_length(from: (i64, i64), to: (i64, i64)) -> i64 {
    let dx = clamp_delta(to.0 - from.0) * FIXED;
    let dy = clamp_delta(to.1 - from.1) * FIXED;
    ((dx * dx + dy * dy) as u64).isqrt() as i64
}

/// 沿折线按路径长度等距取 [`GESTURE_SHAPE_POINTS`] 个点（定点坐标）；总长为零时返回 `None`。
fn resample(points: &[(i32, i32)]) -> Option<[(i64, i64); GESTURE_SHAPE_POINTS]> {
    let at = |index: usize| (i64::from(points[index].0), i64::from(points[index].1));
    let total = path_length(points);
    if total <= 0 {
        return None;
    }
    let mut output = [(0, 0); GESTURE_SHAPE_POINTS];
    let (mut index, mut walked) = (1, 0i64);
    for (slot, sample) in output.iter_mut().enumerate() {
        let target = total * slot as i64 / (GESTURE_SHAPE_POINTS as i64 - 1);
        // 前进到包含目标长度的线段；零长线段直接跳过。
        let mut length = segment_length(at(index - 1), at(index));
        while index + 1 < points.len() && walked + length < target {
            walked += length;
            index += 1;
            length = segment_length(at(index - 1), at(index));
        }
        let (from, to) = (at(index - 1), at(index));
        let along = (target - walked).clamp(0, length);
        let lerp = |a: i64, b: i64| {
            if length == 0 {
                b * FIXED
            } else {
                a * FIXED + clamp_delta(b - a) * FIXED * along / length
            }
        };
        *sample = (lerp(from.0, to.0), lerp(from.1, to.1));
    }
    Some(output)
}

/// 完整轨迹未命中时的一种复核方式。每次从原笔迹判断，不叠加修正。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GestureCorrection {
    Start(GestureShape),
    Release(GestureShape),
    OffCenter(GestureShape),
    UnevenTip(GestureShape),
    AlignedArc(GestureShape),
    TiltedArc(GestureShape),
    TiltedCorner {
        drawn: GestureShape,
        directions: [GestureDirection; 2],
        pivot: u8,
    },
    SmallJitter(GestureShape),
    Smoothed(GestureShape),
    CornerJitter {
        drawn: GestureShape,
        directions: [GestureDirection; 2],
        small_jitter: bool,
    },
    CornerRelease {
        body: GestureShape,
        directions: [GestureDirection; 2],
        allow_release_score: bool,
    },
    ShortFirst {
        drawn: GestureShape,
        directions: [GestureDirection; 2],
    },
    ShortLast {
        drawn: GestureShape,
        directions: [GestureDirection; 2],
    },
}

impl GestureCorrection {
    pub fn score(&self, template: &GestureShape) -> u16 {
        match self {
            Self::Start(shape) | Self::Release(shape) => template.release_score(shape),
            Self::SmallJitter(drawn) => template
                .score_with_similarity(drawn, template.similarity(drawn), true)
                .unwrap_or(0),
            Self::CornerRelease {
                body,
                directions,
                allow_release_score,
            } => {
                // 保留本就允许的松手复核，另外只接受同方向的直角。
                let prior = if *allow_release_score {
                    template.release_score(body)
                } else {
                    0
                };
                if prior >= GESTURE_ACCEPT {
                    return prior;
                }
                let direct = template.similarity(body);
                if direct >= 750
                    && Bend::new(template)
                        .and_then(|b| b.axis_corner())
                        .is_some_and(|(_, legs)| legs == *directions)
                    && matches!(
                        template.score_with_similarity(body, direct, false),
                        Ok(GESTURE_ACCEPT..) | Err(GestureMismatch::ExtraTurn)
                    )
                {
                    GESTURE_ACCEPT
                } else {
                    prior
                }
            }
            Self::CornerJitter {
                drawn,
                directions,
                small_jitter,
            } => {
                let direct = template.similarity(drawn);
                match template.score_with_similarity(drawn, direct, *small_jitter) {
                    // 同一笔也符合中段轻抖的条件时，保留其他模板原有的复核结果。
                    Ok(score) if *small_jitter => score,
                    Err(GestureMismatch::ExtraTurn)
                        if direct >= 750
                            && Bend::new(template)
                                .and_then(|b| b.axis_corner())
                                .is_some_and(|(_, legs)| legs == *directions) =>
                    {
                        GESTURE_ACCEPT
                    }
                    _ => 0,
                }
            }
            Self::Smoothed(filtered) => {
                if template.matches_smoothed(filtered) {
                    GESTURE_ACCEPT
                } else {
                    0
                }
            }
            Self::TiltedArc(drawn) => {
                let (Some(a), Some(b)) = (Bend::new(template), Bend::new(drawn)) else {
                    return 0;
                };
                let Some((axis, direction)) = b.tilted_arc() else {
                    return 0;
                };
                let direct = template.similarity(drawn);
                if a.area.signum() == b.area.signum()
                    && a.area.abs() >= 600
                    && a.arc_direction(axis) == direction
                    && direct >= 500
                    && a.round_single_peak()
                    && a.scaled_score(&b, direct, a.area.abs_diff(b.area)) >= GESTURE_ACCEPT
                {
                    GESTURE_ACCEPT
                } else {
                    0
                }
            }
            Self::UnevenTip(drawn) => {
                let (Some(a), Some(b)) = (Bend::new(template), Bend::new(drawn)) else {
                    return 0;
                };
                let same_tip = (0..2).any(|axis| {
                    let (Some(normal), Some(uneven)) = (a.pointed_turn(axis), b.uneven_tip(axis))
                    else {
                        return false;
                    };
                    (250..=750).contains(&normal.abs())
                        && normal.abs_diff(uneven) <= 400
                        && normal.signum() == uneven.signum()
                });
                if a.area.signum() == b.area.signum()
                    && same_tip
                    && (550..GESTURE_ACCEPT).contains(&template.match_score(drawn))
                {
                    GESTURE_ACCEPT
                } else {
                    0
                }
            }
            Self::AlignedArc(aligned) => {
                let (Some(a), Some(b)) = (Bend::new(template), Bend::new(aligned)) else {
                    return 0;
                };
                if a.same_open_arc(&b) {
                    template.match_score(aligned)
                } else {
                    0
                }
            }
            Self::TiltedCorner {
                drawn,
                directions,
                pivot,
            } => {
                // 保留模板原来的方向、顺序和转角比例，不对所有手势做旋转归一化。
                if let Some((at, legs)) = Bend::new(template).and_then(|b| b.axis_corner())
                    && legs == *directions
                    && at.abs_diff(usize::from(*pivot)) <= GESTURE_SHAPE_POINTS / 5
                    && (500..GESTURE_ACCEPT).contains(&template.match_score(drawn))
                {
                    GESTURE_ACCEPT
                } else {
                    0
                }
            }
            Self::ShortFirst { drawn, directions } | Self::ShortLast { drawn, directions } => {
                // 只和第一段较长的同向直角复核，保持原有判重分数和候选顺序。
                if let Some((pivot, legs)) = Bend::new(template).and_then(|b| b.axis_corner())
                    && legs == *directions
                    && pivot >= GESTURE_SHAPE_POINTS / 2
                    && (500..GESTURE_ACCEPT).contains(&template.match_score(drawn))
                {
                    GESTURE_ACCEPT
                } else {
                    0
                }
            }
            Self::OffCenter(drawn) => {
                // 只复核接近门槛的单尖角。完整轨迹有任何候选时不参与排序。
                let (Some(a), Some(b)) = (Bend::new(template), Bend::new(drawn)) else {
                    return 0;
                };
                if a.same_pointed_turn(&b)
                    && (GESTURE_ACCEPT - 100..GESTURE_ACCEPT).contains(&template.match_score(drawn))
                {
                    GESTURE_ACCEPT
                } else {
                    0
                }
            }
        }
    }
}

/// 起笔时的原始落点。按下偏移最多 6 px，掉头后再核实两个采样间距。
/// 第二、三个采样点把原始落点分段，后续溢出不影响已结束的区段。
#[derive(Clone, Debug, Default)]
struct Opening {
    points: [(i32, i32); 12],
    len: usize,
    second: usize,
    third: usize,
}

impl Opening {
    fn push(&mut self, point: (i32, i32), sample: usize) {
        if let Some(slot) = self.points.get_mut(self.len) {
            *slot = point;
            self.len += 1;
        } else {
            self.len = self.points.len() + 1;
        }
        if sample < 2 {
            self.second = self.len;
        }
        if sample < 3 {
            self.third = self.len;
        }
    }

    fn pivot(&self, origin: (i32, i32), next: (i32, i32)) -> Option<(i32, i32)> {
        // 原来的 3–4 px 分支仍只考虑第二个采样点之前的至多 8 步。
        let steps = self.points[..8].get(..self.second)?;
        for (i, &start) in steps.iter().enumerate() {
            let (dot, cross, span) = turn(origin, start, next);
            // 不能把继续向前的第 5 个像素算作主体的第一步，即使之后明显转向。
            let following = &steps[i + 1..];
            if (3..=4).contains(&span)
                && 2 * dot <= cross.abs()
                && follows_segment(origin, &steps[..i], start)
                && following.iter().all(|&p| {
                    let (dot, cross, _) = turn(origin, start, p);
                    2 * dot <= cross.abs()
                })
                && follows_segment(start, following, next)
            {
                return Some(start);
            }
        }
        None
    }

    fn reverse_pivot(&self, samples: &[(i32, i32)]) -> Option<(usize, (i32, i32))> {
        let origin = samples[0];
        // 看实际掉头的位置。快速划动时，下一包可能已经远远越过按下点。
        let prefix = self.points.get(..self.second + 2)?;
        let i = prefix.windows(2).position(|pair| {
            let (dot, _, span) = turn(origin, pair[0], pair[1]);
            (5..=6).contains(&span) && dot < 0
        })?;
        let start = prefix[i];
        let (index, end) = if i == self.second {
            (2, self.len)
        } else {
            (1, self.third)
        };
        let &[next, after, ..] = samples.get(index + 1..)? else {
            return None;
        };
        let (dot, side, _) = turn(origin, start, next);
        if -dot < side.abs() || !follows_segment(origin, &prefix[..i], start) {
            return None;
        }
        // 转角可能从采样点移到其后 1–2 px 的真实落点。用修正后的位置
        // 分开前后两段，分包时也不能漏掉掉头后的第二次折返。
        let following = self.points.get(i + 1..end)?;
        let at = following.iter().position(|&p| p == next)?;
        (follows_segment(start, &following[..at], next)
            && follows_segment(next, &following[at + 1..], after))
        .then_some((index, start))
    }
}

/// 中间点须沿线段单调前进，允许坐标取整带来的不足 1 px 的偏差。
fn follows_segment(from: (i32, i32), steps: &[(i32, i32)], to: (i32, i32)) -> bool {
    follows_segment_with_tolerance(from, steps, to, 1)
}

/// 参照向量从终点指向起点，因此前进时点积从 0 递减，到终点取 limit。
fn follows_segment_with_tolerance(
    from: (i32, i32),
    steps: &[(i32, i32)],
    to: (i32, i32),
    tolerance_px: i64,
) -> bool {
    let (limit, _, span) = turn(to, from, to);
    let mut previous = 0;
    for &point in steps {
        let (dot, cross, _) = turn(to, from, point);
        if cross.abs() >= tolerance_px * span || dot >= previous || dot <= limit {
            return false;
        }
        previous = dot;
    }
    true
}

/// 采样区间从 1 开始。区间内的小步按上报顺序计数，封口的采样点排在最后。
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct CornerStep {
    interval: u8,
    order: u8,
}

/// 每个方向只记录首次和末次中断。单独横移 1 px 后又沿主轴前进，
/// 可以视为坐标取整。连续横移、反向或收笔时的横移仍然算作中断。
#[derive(Clone, Debug, Default)]
struct AxisProgress {
    first: Option<CornerStep>,
    last: CornerStep,
    // 最后一次沿主轴前进时已经存在的中断。松手回拉不能抹掉此前的折返。
    before_release: CornerStep,
    advancing: bool,
    paused: bool,
}

impl AxisProgress {
    fn observe(&mut self, previous: CornerStep, step: CornerStep, advances: bool, sideways: bool) {
        let pause = sideways && self.advancing;
        if advances {
            self.before_release = self.last;
        }
        if !advances && !pause {
            self.first
                .get_or_insert(if self.paused { previous } else { step });
            self.last = step;
        }
        self.advancing = advances;
        self.paused = pause;
    }
}

#[derive(Clone, Debug, Default)]
struct CornerProgress {
    up: AxisProgress,
    down: AxisProgress,
    left: AxisProgress,
    right: AxisProgress,
    previous: CornerStep,
}

impl CornerProgress {
    fn observe(&mut self, index: usize, (x, y): (i32, i32), (u, v): (i32, i32), within: bool) {
        const { assert!(TRACE_POINTS <= u8::MAX as usize) };
        let interval = index as u8;
        // 罕见的密集往返使序号饱和时，不再用区间内的顺序放宽判断。
        let order = if !within {
            u8::MAX
        } else if self.previous.interval == interval {
            self.previous.order.saturating_add(1)
        } else {
            0
        };
        let step = CornerStep { interval, order };
        let horizontal = y == v && x.abs_diff(u) == 1;
        let vertical = x == u && y.abs_diff(v) == 1;
        self.up.observe(self.previous, step, v < y, horizontal);
        self.down.observe(self.previous, step, v > y, horizontal);
        self.left.observe(self.previous, step, u < x, vertical);
        self.right.observe(self.previous, step, u > x, vertical);
        self.previous = step;
    }

    fn follows(&self, corner: usize, [first, last]: [GestureDirection; 2], released: bool) -> bool {
        use GestureDirection::{Down, Left, Right, Up};
        let progress = |dir| match dir {
            Up => Some(&self.up),
            Down => Some(&self.down),
            Left => Some(&self.left),
            Right => Some(&self.right),
            _ => None,
        };
        let (Some(a), Some(b)) = (progress(first), progress(last)) else {
            return false;
        };
        if b.paused || a.first.is_some_and(|p| usize::from(p.interval) <= corner) {
            return false;
        }
        // 真实转折可能落在采样点之后的几小步里。第一段的末步必须
        // 早于第一段的首次中断，两段不能借用同一次回拉。
        let stop = if released { b.before_release } else { b.last };
        let end = usize::from(stop.interval);
        end <= corner
            || (end == corner + 1 && stop.order != u8::MAX && a.first.is_none_or(|p| stop < p))
    }
}

/// 两个采样间距内的短尾。按每步一个像素，保留起点和两轴各五步。
const HOOK_SPAN: u32 = 2 * TRACE_SPACING_PX as u32;

#[derive(Clone, Copy)]
struct CornerStop {
    tip: (i32, i32),
    len: usize,
    direction: GestureDirection,
}

#[derive(Clone, Debug, Default)]
struct ReleaseTrail {
    points: [(i32, i32); 2 * (HOOK_SPAN as usize - 1) + 1],
    next: usize,
    filled: usize,
    // 分别从末次和倒数第二次采样之后开始计数。
    pending: usize,
    total: usize,
}

impl ReleaseTrail {
    fn push(&mut self, point: (i32, i32), sampled: bool) {
        self.points[self.next] = point;
        self.next = (self.next + 1) % self.points.len();
        self.filled = (self.filled + 1).min(self.points.len());
        if sampled {
            self.total = self.pending;
            self.pending = 0;
        } else {
            self.pending = (self.pending + 1).min(self.points.len() + 1);
        }
        self.total = (self.total + 1).min(self.points.len() + 1);
    }

    fn suffix(
        &self,
        count: usize,
    ) -> Option<impl ExactSizeIterator<Item = (i32, i32)> + DoubleEndedIterator + '_> {
        let size = self.points.len();
        if count == 0 || count > self.filled {
            return None;
        }
        let start = self.next + size - count;
        Some((start..start + count).map(move |i| self.points[i % size]))
    }

    // 从松手点寻找连续沿单轴回拉的起点。紧邻起点的上一步必须在同一轴上前进。
    fn corner_stop(&self, len: usize) -> Option<CornerStop> {
        use GestureDirection::{Down, Left, Right, Up};
        use std::cmp::Ordering::{Equal, Greater, Less};
        let mut points = self.suffix(self.filled)?.rev();
        let tip = points.next()?;
        let mut anchor = points.next()?;
        let direction = match (anchor.0.cmp(&tip.0), anchor.1.cmp(&tip.1)) {
            (Less, Equal) => Left,
            (Greater, Equal) => Right,
            (Equal, Less) => Up,
            (Equal, Greater) => Down,
            _ => return None,
        };
        for (i, p) in points.enumerate() {
            let count = i + 1;
            let (dot, cross, span) = turn(tip, anchor, p);
            if span > 4 || count > self.total {
                return None;
            }
            if dot < 0 && cross.abs() <= -dot {
                return Some(CornerStop {
                    tip: anchor,
                    len: len - usize::from(count > self.pending),
                    direction,
                });
            }
            if cross != 0 || dot <= 0 {
                return None;
            }
            anchor = p;
        }
        None
    }

    // 从松手点逆向检查三段。两段同向回拉之间要有明确的横移，
    // 每段都至少走两像素。多个连续小步和一次上报的位移等价。
    fn hook(&self) -> Option<([i32; 2], usize)> {
        // 三段可能横跨多个采样点，不受最近两个采样点计数重置的影响。
        let mut points = self
            .suffix(self.filled)?
            .rev()
            .map(|(x, y)| [x, y])
            .peekable();
        let tip = points.next()?;
        let axis = usize::from(tip[0] == points.peek()?[0]);
        let mut cursor = tip;
        let mut segment = |along: usize| {
            let start = cursor;
            let direction = points.peek()?[along].cmp(&start[along]);
            while let Some(&p) = points.peek() {
                if p[1 - along] != start[1 - along] || p[along].cmp(&cursor[along]) != direction {
                    break;
                }
                cursor = p;
                points.next();
            }
            (cursor[along].abs_diff(start[along]) >= 2).then_some(direction)
        };
        let end = segment(axis)?;
        segment(1 - axis)?;
        (segment(axis)? == end
            && cursor[0].abs_diff(tip[0]).max(cursor[1].abs_diff(tip[1])) < HOOK_SPAN)
            .then_some((cursor, axis))
    }
}

/// 固定容量的轨迹记录器；只接收显式提供的物理坐标。
#[derive(Clone, Debug)]
pub struct GestureTrace {
    origin: (i32, i32),
    tip: (i32, i32),
    // 采样间距内沿原线继续前进的末点，等下一次有效位移确认是否转弯。
    corner: Option<(i32, i32)>,
    // 斜线取整后可能不再严格共线。仅在常规采样太短时试用最近一次确认的拐点。
    rounded: Option<(i32, i32)>,
    clipped: Option<(usize, (i32, i32))>,
    // 两小段都取整时，仅看相邻点会错过尖点。另记原始落点和回程的首个采样下标。
    skipped_tip: Option<(usize, (i32, i32))>,
    trail: ReleaseTrail,
    short: short_stroke::ShortStroke,
    progress: CornerProgress,
    opening: Opening,
    started: bool,
    points: [(i32, i32); TRACE_POINTS],
    len: usize,
    spacing: i64,
}

impl GestureTrace {
    pub fn new(origin: (i32, i32)) -> Self {
        let mut points = [(0, 0); TRACE_POINTS];
        points[0] = origin;
        Self {
            origin,
            tip: origin,
            corner: None,
            rounded: None,
            clipped: None,
            skipped_tip: None,
            trail: ReleaseTrail::default(),
            short: short_stroke::ShortStroke::new(),
            progress: CornerProgress::default(),
            opening: Opening::default(),
            started: false,
            points,
            len: 1,
            spacing: TRACE_SPACING_PX,
        }
    }

    pub fn origin(&self) -> (i32, i32) {
        self.origin
    }

    /// 是否曾离开按下点达到 [`GESTURE_START_PX`]。
    pub fn started(&self) -> bool {
        self.started
    }

    /// 在起步时限内松开时，筛出未越过起步半径但长度和跨度足够的整笔轨迹。
    /// 仍须比较所有模板，再用 [`GestureShape::matches_compact_arc`] 检查唯一候选。
    /// 此方法不判断时间，也不提前认领点击。
    pub fn compact_candidate(&self) -> Option<GestureShape> {
        if self.started || self.len < 4 || self.spacing != TRACE_SPACING_PX {
            return None;
        }
        let (width, height) = self.dimensions();
        if width.max(height) < GESTURE_START_PX || width.min(height) < GESTURE_START_PX / 2 {
            return None;
        }
        self.shape().ok()
    }

    fn dimensions(&self) -> (u32, u32) {
        let (mut left, mut top) = self.origin;
        let (mut right, mut bottom) = self.origin;
        for &(x, y) in self.points[..self.len].iter().chain([&self.tip]) {
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
        (left.abs_diff(right), top.abs_diff(bottom))
    }

    pub fn push(&mut self, position: (i32, i32)) {
        let delta = |from: (i32, i32)| {
            (
                i64::from(position.0) - i64::from(from.0),
                i64::from(position.1) - i64::from(from.1),
            )
        };
        let moved = position != self.tip;
        let last = self.points[self.len - 1];
        let (dx, dy) = delta(last);
        let within_spacing = dx.abs() < self.spacing && dy.abs() < self.spacing;
        if moved && self.spacing == TRACE_SPACING_PX {
            self.short.push(delta(self.origin));
            self.trail.push(position, !within_spacing);
            self.progress
                .observe(self.len, self.tip, position, within_spacing);
        }
        self.tip = position;
        if !self.started {
            let (dx, dy) = delta(self.origin);
            let start = i64::from(GESTURE_START_PX);
            // 各轴先与阈值比较，只有较小差值才平方，极端坐标不会溢出。
            self.started =
                dx.abs() >= start || dy.abs() >= start || dx * dx + dy * dy >= start * start;
        }
        if moved && (self.len < 4 || (self.len == 4 && within_spacing)) {
            self.opening
                .push(position, self.len - usize::from(within_spacing));
        }
        if within_spacing {
            if moved && self.len >= 2 && self.spacing == TRACE_SPACING_PX {
                self.track_short_tip(last, position);
            }
            if (dx, dy) == (0, 0) {
                self.corner = None;
                self.rounded = None;
            } else if self.len >= 2 {
                let previous = self.points[self.len - 2];
                let (dot, cross, span) = turn(previous, last, position);
                if dot > 0 && cross == 0 {
                    self.corner = Some(position);
                }
                // 沿前一段继续前进，偏角小于 45°，到延长线的垂直距离不足 1 px。
                // 保留沿来向最远的一点，避免回程的第一个像素覆盖尖角。
                if cross.abs() < dot.min(span)
                    && self
                        .rounded
                        .is_none_or(|old| turn(previous, last, old).0 < dot)
                {
                    self.rounded = Some(position);
                }
            }
            return;
        }
        if let Some(corner) = self.corner.take() {
            // 转向明显时把上一采样点推到真实拐角，避免短折线被斜切。
            // 共线或直接回退时维持原采样，不增加缓冲点数。
            let (dot, cross, _) = turn(last, corner, position);
            if cross.abs() > dot.abs() {
                self.points[self.len - 1] = corner;
                self.rounded = None;
            }
        }
        if let Some(corner) = self.rounded.take() {
            // 用完整来段判定尖角，避免把一两个像素的取整方向当成画笔方向。
            // 窄 V 可超过 135°，近乎原路折返或沿直线前进仍跳过。
            let (dot, cross, _) = turn(self.points[self.len - 2], corner, position);
            if cross.abs() > dot && 2 * cross.abs() > -dot {
                self.clipped = Some((self.len - 1, corner));
            }
        }
        if self.len == TRACE_POINTS {
            self.clipped = None;
            self.skipped_tip = None;
            // 隔点抽稀并把间距加倍：形状保持，长轨迹的工作量与内存仍有界。
            for index in 1..TRACE_POINTS / 2 {
                self.points[index] = self.points[index * 2];
            }
            self.len = TRACE_POINTS / 2;
            self.spacing = self.spacing.saturating_mul(2);
        }
        self.points[self.len] = position;
        self.len += 1;
    }

    /// 当前轨迹的形状；总长不足 [`GESTURE_MIN_LENGTH_PX`] 时返回错误。
    pub fn shape(&self) -> Result<GestureShape, GestureShapeError> {
        self.finish(None, self.len, self.tip)
    }

    /// 仅在短手势的末段确实掉头时保留尾钩。直行中的小台阶和
    /// 尚未越过起步半径的小弧线沿用原有规则。
    pub fn ending(&self) -> GestureEnding {
        if !self.started || self.spacing != TRACE_SPACING_PX || self.len < 4 {
            return GestureEnding::Normal;
        }
        let Some((anchor, axis)) = self.trail.hook() else {
            return GestureEnding::Normal;
        };
        let (width, height) = self.dimensions();
        if width.max(height) > 2 * GESTURE_MIN_LENGTH_PX {
            return GestureEnding::Normal;
        }
        // 离开拐点两个采样间距再检查来向，避免放大末尾一两个像素的偏差。
        let approach = self.points[..self.len - 1]
            .iter()
            .rev()
            .map(|&(x, y)| [x, y])
            .find(|p| p[0].abs_diff(anchor[0]).max(p[1].abs_diff(anchor[1])) >= HOOK_SPAN);
        if let Some(p) = approach
            // 弧线收尾时也可能出现台阶。整段必须朝来路折返。
            && turn((p[0], p[1]), (anchor[0], anchor[1]), self.tip).0 < 0
            && p[axis].cmp(&anchor[axis]) == [self.tip.0, self.tip.1][axis].cmp(&anchor[axis])
            && 2 * p[axis].abs_diff(anchor[axis]) >= p[1 - axis].abs_diff(anchor[1 - axis])
        {
            GestureEnding::Hook
        } else {
            GestureEnding::Normal
        }
    }

    /// 仅在完整轨迹没有任何候选时使用。保留原有收笔复核的优先级，不叠加修正。
    pub fn correction(&self) -> Option<GestureCorrection> {
        self.shape_with_correction().ok()?.1
    }

    /// 取得完整形状和首选纠偏。需要依次复核所有候选时使用 [`Self::shape_with_retries`]。
    pub fn shape_with_correction(
        &self,
    ) -> Result<(GestureShape, Option<GestureCorrection>), GestureShapeError> {
        let full = self.shape()?;
        Ok((full, self.correction_for(&full, self.ending())))
    }

    /// 试画时取得整笔和按顺序复核的画法。每轮都要比较全部模板，
    /// 仅在这一轮完全没有命中、待选或受限候选时才进入下一轮。
    pub fn shape_with_retries(
        &self,
    ) -> Result<(GestureShape, impl Iterator<Item = GestureCorrection> + '_), GestureShapeError>
    {
        let (full, first) = self.shape_with_correction()?;
        Ok((full, self.retries(first)))
    }

    pub(crate) fn retries(
        &self,
        first: Option<GestureCorrection>,
    ) -> impl Iterator<Item = GestureCorrection> + '_ {
        // 长边倾斜时，直角的首尾可能看起来像偏斜的尖角。先保留尖角的
        // 全部结果，只有调用方继续取下一项时才从原始采样核实直角。
        let corner = std::iter::once_with(move || {
            let (GestureCorrection::OffCenter(full) | GestureCorrection::UnevenTip(full)) = first?
            else {
                return None;
            };
            // 很宽的 V 也可能有一个直角。若首尾在任一轴只相隔整幅的
            // 六分之一以内，保留尖角的判断，不用近乎齐平的两端推断方向。
            let (width, height) = self.dimensions();
            if self.origin.0.abs_diff(self.tip.0) <= width / 6
                || self.origin.1.abs_diff(self.tip.1) <= height / 6
            {
                return None;
            }
            self.corner_correction(&full, full.turn_profile().as_ref(), false, None)
                .filter(|c| matches!(c, GestureCorrection::TiltedCorner { .. }))
        });
        first.into_iter().chain(corner.flatten())
    }

    /// 引擎已比较完整轨迹。纠偏不得把接近闭合的整笔拆成开口手势。
    pub(crate) fn correction_for(
        &self,
        full: &GestureShape,
        ending: GestureEnding,
    ) -> Option<GestureCorrection> {
        if ending == GestureEnding::Hook {
            return None;
        }
        let bend = Bend::new(full);
        if bend.as_ref().is_some_and(|b| b.nearly_closed()) {
            return None;
        }
        let profile = full.turn_profile();
        let retry = self.stroke_correction(full, bend.as_ref(), profile.as_ref());
        let small_jitter = matches!(retry, Some(GestureCorrection::SmallJitter(_)));
        let retry = if retry.is_none() || small_jitter {
            self.corner_correction(full, profile.as_ref(), small_jitter, None)
                .or(retry)
        } else {
            retry
        };
        match retry {
            None if profile.as_ref().is_some_and(TurnProfile::has_reversal) => {
                self.corner_release(None).or_else(|| {
                    if profile?.inner_turn() {
                        return None;
                    }
                    self.reverse_start().map(GestureCorrection::Start)
                })
            }
            Some(GestureCorrection::Release(body)) => self.corner_release(Some(&body)).or(retry),
            _ => retry,
        }
    }

    fn stroke_correction(
        &self,
        full: &GestureShape,
        bend: Option<&Bend<'_>>,
        profile: Option<&TurnProfile>,
    ) -> Option<GestureCorrection> {
        let endpoint = || {
            self.release_candidate()
                .map(GestureCorrection::Release)
                .or_else(|| self.start_variant().map(GestureCorrection::Start))
        };
        // 先核对原始跨度。小手势里的轻微抖动会随整笔一起放大，优先保留完整笔迹。
        // 只放宽中段检查。明确回拉不能通过对齐弧线或去掉首尾变成另一种手势。
        if let Some(profile) = profile
            && profile.inner_turn()
        {
            let small = self.inner_motion_within(profile.inner, 4);
            // 原本就存在第二个峰时，放宽中段检查也无法命中，保留起笔和收笔复核。
            if small && !profile.secondary_peak() {
                return Some(GestureCorrection::SmallJitter(*full));
            }
            // 已绑定折返手势时，允许只修正端点，不能抹掉中间的折返。
            return endpoint()
                .filter(|candidate| match candidate {
                    GestureCorrection::Release(variant) | GestureCorrection::Start(variant) => {
                        small || variant.turn_profile().is_some_and(|p| p.inner_turn())
                    }
                    _ => false,
                })
                .or_else(|| {
                    self.smooth_wobble(bend?, profile.inner, small)
                        .map(GestureCorrection::Smoothed)
                });
        }
        endpoint().or_else(|| {
            let bend = bend?;
            // 等距采样的前四成就完成第一段，转角可能远早于模板。
            if let Some((pivot, directions)) = bend.axis_corner()
                && 5 * pivot <= 2 * (GESTURE_SHAPE_POINTS - 1)
            {
                return Some(GestureCorrection::ShortFirst {
                    drawn: *full,
                    directions,
                });
            }
            if (0..2).any(|axis| bend.pointed_turn(axis).is_some()) {
                return Some(GestureCorrection::OffCenter(*full));
            }
            if let Some(aligned) = bend.aligned_arc() {
                return Some(GestureCorrection::AlignedArc(aligned));
            }
            if (0..2).any(|axis| bend.uneven_tip(axis).is_some() && self.keeps_direction(axis)) {
                return Some(GestureCorrection::UnevenTip(*full));
            }
            bend.tilted_arc()
                .map(|_| GestureCorrection::TiltedArc(*full))
        })
    }

    // 只复核多处连续抖动的短笔。保留按下和松手点，所有中间点都从原始邻点计算，
    // 不让一次平滑影响下一点。已有的单次回拉、起笔和收笔复核均优先。
    fn smooth_wobble(&self, full: &Bend<'_>, inner: i32, small: bool) -> Option<GestureShape> {
        if !self.started || self.len < 8 || self.spacing != TRACE_SPACING_PX {
            return None;
        }
        let (width, height) = self.dimensions();
        if width.max(height) > 2 * GESTURE_MIN_LENGTH_PX
            || (!small && !self.inner_motion_within(inner, 6))
        {
            return None;
        }
        let last = self.len - 1 + usize::from(self.points[self.len - 1] != self.tip);
        // 上面已限制整笔跨度，局部坐标也适用于靠近 i32 边界的原始位置。
        let at = |i: usize| {
            let (x, y) = if i == last { self.tip } else { self.points[i] };
            (x - self.origin.0, y - self.origin.1)
        };
        let mut points = [(0, 0); TRACE_POINTS + 1];
        points[last] = at(last);
        let mut count = 0;
        let mut first = last;
        let mut end = 0;
        for (i, point) in points.iter_mut().enumerate().take(last).skip(1) {
            let (a, b, c) = (at(i - 1), at(i), at(i + 1));
            *point = b;
            let (x, y) = (b.0 - a.0, b.1 - a.1);
            let (u, v) = (c.0 - b.0, c.1 - b.1);
            if x.abs().max(y.abs()).max(u.abs()).max(v.abs()) > 7 {
                continue;
            }
            // 按 1:2:1 加权，两个方向上各自最多移动 3 个物理像素。
            let adjust = |delta: i32| (delta + 2 * delta.signum()) / 4;
            let (sx, sy) = (adjust(u - x), adjust(v - y));
            if sx.abs().max(sy.abs()) > 3 {
                continue;
            }
            if x * u + y * v < 0 && (sx != 0 || sy != 0) {
                count += 1;
                first = first.min(i);
                end = i;
            }
            *point = (b.0 + sx, b.1 + sy);
        }
        // 单个拐角附近的来回不能解释成整段抖动。抖动增加的路程不计入长度下限。
        let points = &points[..=last];
        if count < 4
            || end < first + 4
            || path_length(points) < i64::from(GESTURE_MIN_LENGTH_PX) * FIXED
        {
            return None;
        }
        let filtered = GestureShape::from_polyline(points).ok()?;
        if !filtered.turn_profile()?.is_simple() || full.original.similarity(&filtered) < 800 {
            return None;
        }
        // 圆弧的内凹容易被抹去，限于原始开口跨过九成以上且回拉不超过 4 px 的笔迹。
        if Bend::new(&filtered)?.chord_profile()?.ratio < 850
            && (!small || !full.travel.iter().any(|&(gap, rest)| gap >= 12 * rest))
        {
            return None;
        }
        Some(filtered)
    }

    // 等距采样可能略过回拉的最远点。按原始跨度估算后，再核对实收坐标。
    fn inner_motion_within(&self, inner: i32, pixels: i32) -> bool {
        let (width, height) = self.dimensions();
        if i64::from(inner) * i64::from(width.max(height)) > i64::from(pixels) * (2 * EXTENT) {
            return false;
        }
        // inner 至少 120，pixels 最大为 6，原始跨度至多 100 px。
        let (x, y) = self.origin;
        let (dx, dy) = (self.tip.0 - x, self.tip.1 - y);
        let chord = dx * dx + dy * dy;
        let limit = pixels * dx.abs().max(dy.abs());
        let points = &self.points[..self.len];
        let along = points
            .iter()
            .map(|&(u, v)| ((u - x) * dx + (v - y) * dy).clamp(0, chord));
        if largest_drop(along) > limit {
            return false;
        }
        let offset = |&(u, v): &(i32, i32)| (u - x) * dy - (v - y) * dx;
        let Some((pivot, peak)) = points
            .iter()
            .map(offset)
            .enumerate()
            .max_by_key(|(_, h)| h.abs())
        else {
            return false;
        };
        let height = |p| (offset(p) * peak.signum()).max(0);
        largest_drop(points[..pivot].iter().map(height)) <= limit
            && largest_drop(points[pivot + 1..].iter().rev().map(height)) <= limit
    }

    // 等距重采样可能跨过短折返。沿 V 的主轴检查实收点，保留一个采样间隔以内的抖动。
    fn keeps_direction(&self, axis: usize) -> bool {
        let at = |(x, y): (i32, i32)| i64::from([x, y][axis]);
        let direction = (at(self.tip) - at(self.origin)).signum();
        let mut furthest = at(self.origin) * direction;
        self.points[..self.len].iter().chain([&self.tip]).all(|&p| {
            let next = at(p) * direction;
            furthest = furthest.max(next);
            furthest - next < TRACE_SPACING_PX
        })
    }

    // 仅当回拉前的主体本身满足短直角轻抖条件时复核，不递归纠偏。
    fn corner_release(&self, release: Option<&GestureShape>) -> Option<GestureCorrection> {
        if !self.started || self.len < 3 || self.spacing != TRACE_SPACING_PX {
            return None;
        }
        let stop = self.trail.corner_stop(self.len)?;
        let body = self.finish(None, stop.len, stop.tip).ok()?;
        if release.is_some_and(|prior| *prior != body) {
            return None;
        }
        let profile = body.turn_profile()?;
        if release.is_some() && !profile.has_reversal() {
            return None;
        }
        // 主体仅有中段回摆时，连同松手回拉一起核对四像素上限。
        if profile.inner_turn()
            && !profile.secondary_peak()
            && !profile.retraced()
            && !self.inner_motion_within(profile.inner, 4)
        {
            return None;
        }
        let GestureCorrection::CornerJitter { directions, .. } =
            self.corner_correction(&body, Some(&profile), false, Some(stop))?
        else {
            return None;
        };
        (directions[1] == stop.direction).then_some(GestureCorrection::CornerRelease {
            body,
            directions,
            allow_release_score: release.is_some(),
        })
    }

    // 用实收坐标找离首尾连线最远的拐角。短边在 32 个采样点里可能只剩四五点，
    // 短笔里一两像素的横向抖动也可能被放大成第二个拐角。
    fn corner_correction(
        &self,
        full: &GestureShape,
        profile: Option<&TurnProfile>,
        small_jitter: bool,
        stop: Option<CornerStop>,
    ) -> Option<GestureCorrection> {
        use GestureDirection::{Left, Right};
        let inner = profile.is_some_and(TurnProfile::inner_turn);
        let jitter = profile.is_some_and(|p| p.secondary_peak() || p.retraced());
        if stop.is_none() && inner && !jitter {
            return None;
        }
        let (len, tip) = stop.map_or((self.len, self.tip), |s| (s.len, s.tip));
        let end = len - usize::from(self.points[len - 1] == tip);
        let steps = self.points.get(1..end)?;
        let (i, &corner) = steps
            .iter()
            .enumerate()
            .max_by_key(|(_, p)| turn(self.origin, **p, tip).1.abs())?;
        let (first, long, drift) = corner_leg(self.origin, corner);
        let (last, short, side) = corner_leg(corner, tip);
        let horizontal = |d| matches!(d, Left | Right);
        if horizontal(first) == horizontal(last) {
            return None;
        }
        let directions = [first, last];
        let follows = |tolerance| {
            follows_segment_with_tolerance(self.origin, &steps[..i], corner, tolerance)
                && follows_segment_with_tolerance(corner, &steps[i + 1..], tip, tolerance)
        };
        // 长横短竖等画法保留原来的短边要求。长段的倾斜按自身长度限制，
        // 超出原容差时额外检查未采样的中途折返，只复核完整笔画。
        if !inner
            && short >= i64::from(GESTURE_START_PX)
            && (4 * short..=8 * short).contains(&long)
            && 16 * drift <= long
            && follows_segment_with_tolerance(self.origin, &steps[..i], corner, 2)
        {
            let tail = &steps[i + 1..];
            let straight =
                4 * side <= short && follows_segment_with_tolerance(corner, tail, tip, 2);
            let matched = if straight && 4 * drift <= short {
                true
            } else if stop.is_some() || jitter || self.spacing != TRACE_SPACING_PX {
                false
            } else if straight {
                self.progress.follows(i + 1, directions, false)
            } else {
                long + side <= 8 * short && self.rounded_short_leg(i + 1, tail, directions)
            };
            if matched {
                return Some(GestureCorrection::ShortLast {
                    drawn: *full,
                    directions,
                });
            }
        }
        if stop.is_none()
            && !small_jitter
            && self.started
            && self.spacing == TRACE_SPACING_PX
            && profile.is_some_and(|p| p.is_simple() && !p.retraced())
        {
            return self.tilted_corner(full, steps, i, directions);
        }
        // 只复核两段都足够明确的短直角。抖动增加的路程不计入长度，
        // 每段沿主轴须持续前进，防止把末尾横移或回钩当成轻抖。
        let length = long + short;
        let minimum = i64::from(GESTURE_MIN_LENGTH_PX);
        if (stop.is_none() && !jitter)
            || !self.started
            || self.spacing != TRACE_SPACING_PX
            || !(minimum..=2 * minimum).contains(&length)
            || 4 * long.min(short) < length
            || 4 * drift > long
            || 4 * side > short
            || !self.progress.follows(i + 1, directions, stop.is_some())
            || !follows(4)
        {
            return None;
        }
        Some(GestureCorrection::CornerJitter {
            drawn: *full,
            directions,
            small_jitter,
        })
    }

    fn tilted_corner(
        &self,
        full: &GestureShape,
        steps: &[(i32, i32)],
        i: usize,
        directions: [GestureDirection; 2],
    ) -> Option<GestureCorrection> {
        // 采样可能削去拐点，使本来竖直的短边看起来也斜了。若相邻采样间距
        // 中有更远的实际落点，按它量两段，旧采样点仍须通过第一段的检查。
        let distance = |p| turn(self.origin, p, self.tip).1.abs();
        let (at, corner, before) = match self.clipped {
            Some((at, p)) if (i..=i + 1).contains(&at) && distance(p) > distance(steps[i]) => {
                (at, p, at)
            }
            _ => (i + 1, steps[i], i),
        };
        let (first, a, lean_a) = corner_leg(self.origin, corner);
        let (last, b, lean_b) = corner_leg(corner, self.tip);
        let (dot, cross, _) = turn(self.origin, corner, self.tip);
        // 两段各自偏斜 1/8 到 1/3，夹角与直角相差不超过约 7°。
        // 短边至少占四分之一，长短比在 3:1 边界允许 1 px 取整。
        if [first, last] != directions
            || a.min(b) < i64::from(GESTURE_START_PX)
            || a.max(b) > 3 * a.min(b) + 1
            || !(3 * lean_a..=8 * lean_a).contains(&a)
            || !(3 * lean_b..=8 * lean_b).contains(&b)
            || 8 * dot.abs() > cross.abs()
            || !self.progress.follows(at, directions, false)
            || !follows_segment_with_tolerance(self.origin, &steps[..before], corner, 3)
            || !follows_segment_with_tolerance(corner, &steps[at..], self.tip, 3)
        {
            return None;
        }
        let total = a + b;
        let pivot = ((GESTURE_SHAPE_POINTS - 1) as i64 * a + total / 2) / total;
        Some(GestureCorrection::TiltedCorner {
            drawn: *full,
            directions,
            pivot: pivot as u8,
        })
    }

    // 圆角过渡仍沿第一方向前进。用到终点的有向距离检查两轴，不能把
    // 单纯的斜收尾当作转角。至少留出三分之一短边，实际走过最后一段直线。
    fn rounded_short_leg(
        &self,
        index: usize,
        tail: &[(i32, i32)],
        directions: [GestureDirection; 2],
    ) -> bool {
        let [first, last] = directions;
        let tip = self.tip;
        let remaining = |(x, y): (i32, i32)| {
            let dx = i64::from(tip.0) - i64::from(x);
            let dy = i64::from(tip.1) - i64::from(y);
            let project = |(u, v): (i32, i32)| dx * i64::from(u) + dy * i64::from(v);
            (project(first.vector()), project(last.vector()))
        };
        let (side, short) = remaining(self.points[index]);
        // 拐点可能落在上一个采样间隔内，最多多计两像素的横向位移。
        if side <= 0 || 2 * (side - (TRACE_SPACING_PX - 1)) > short {
            return false;
        }
        let (mut prior_side, mut prior_rise) = (side, short);
        let mut aligned = false;
        for &point in tail {
            let (across, along) = remaining(point);
            if !(0..=prior_side).contains(&across) || !(1..prior_rise).contains(&along) {
                return false;
            }
            // 圆角先靠近末段再沿它前进。当前点若落到上一点与终点连线的
            // 外侧至少 1 px，就得再横移一次才能到达终点，属于阶梯形。
            if across * prior_rise >= prior_side * along + prior_rise {
                return false;
            }
            aligned |= across <= 1 && 3 * along >= short;
            (prior_side, prior_rise) = (across, along);
        }
        // 转弯开始时可能仍以横向移动为主，第一步仅上升一个像素时，
        // 也可从下一采样点核实两段连续前进。末段的折返仍然会中断。
        aligned
            && (self.progress.follows(index, directions, false)
                || (tail.first().is_some_and(|&p| short - remaining(p).1 == 1)
                    && self.progress.follows(index + 1, directions, false)))
    }

    fn start_variant(&self) -> Option<GestureShape> {
        if self.len < 4 || self.spacing != TRACE_SPACING_PX {
            return None;
        }
        let start = self.opening.pivot(self.origin, self.points[2])?;
        self.start_body(1, start, 0).map(|(body, _)| body)
    }

    // 5–6 px 的反向偏移可能刚好到达第二个采样点。只在完整轨迹多出
    // 一次折返且没有其他纠偏时尝试，主体必须有一个明确、平顺的转弯。
    fn reverse_start(&self) -> Option<GestureShape> {
        if !self.started || self.len < 4 || self.spacing != TRACE_SPACING_PX {
            return None;
        }
        let (index, start) = self.opening.reverse_pivot(&self.points[..self.len])?;
        let offset = path_length(&[self.origin, start]);
        // 原规则允许 32 px 的主体带 4 px 起笔偏移。偏移变长时，
        // 主体也须至少是它的八倍，按实际距离计入斜向偏移。
        let (body, profile) = self.start_body(index, start, 8 * offset)?;
        (profile.is_simple() && !profile.retraced()).then_some(body)
    }

    fn start_body(
        &self,
        index: usize,
        start: (i32, i32),
        minimum: i64,
    ) -> Option<(GestureShape, TurnProfile)> {
        let &[next, after, ..] = self.points.get(index + 1..self.len)? else {
            return None;
        };
        // 紧跟着的短段须与后续笔画方向一致，避免把连续的小折角删成单折线。
        let (forward, side, step) = turn(start, next, after);
        if step <= 6 && forward <= 2 * side.abs() {
            return None;
        }
        let length = path_length(&[start, next])
            + path_length(&self.points[index + 1..self.len])
            + path_length(&[self.points[self.len - 1], self.tip]);
        if length < minimum || length > 2 * i64::from(GESTURE_MIN_LENGTH_PX) * FIXED {
            return None;
        }
        let variant = self.finish(Some((index, start)), self.len, self.tip).ok()?;
        Some((variant, variant.turn_profile()?))
    }

    /// 仅在完整轨迹没有任何匹配（包括被保护的候选）时复核短笔的收尾。
    /// 录制、保存和判重始终使用 [`Self::shape`]，这里最多剔除一个采样间距附近的末段。
    pub fn release_variant(&self) -> Option<GestureShape> {
        match self.correction()? {
            GestureCorrection::Release(variant)
            | GestureCorrection::CornerRelease {
                body: variant,
                allow_release_score: true,
                ..
            } => Some(variant),
            GestureCorrection::CornerRelease {
                allow_release_score: false,
                ..
            }
            | GestureCorrection::Start(_)
            | GestureCorrection::OffCenter(_)
            | GestureCorrection::UnevenTip(_)
            | GestureCorrection::TiltedArc(_)
            | GestureCorrection::TiltedCorner { .. }
            | GestureCorrection::SmallJitter(_)
            | GestureCorrection::CornerJitter { .. }
            | GestureCorrection::Smoothed(_)
            | GestureCorrection::AlignedArc(_)
            | GestureCorrection::ShortFirst { .. }
            | GestureCorrection::ShortLast { .. } => None,
        }
    }

    fn release_candidate(&self) -> Option<GestureShape> {
        if self.len < 3 || self.spacing != TRACE_SPACING_PX {
            return None;
        }
        // 密集上报时，实际收笔点可能比末次采样多走一两像素，回拉后
        // 仍未跨出这个采样间距。否则从上一个采样点开始核对尾笔。
        let last = self.len - 1;
        self.release_from(last, self.trail.pending)
            .or_else(|| self.release_from(last - 1, self.trail.total))
    }

    fn release_from(&self, at: usize, count: usize) -> Option<GestureShape> {
        // 只容许间隔内继续前进的两步和回拉的四步。
        if at < 2 || count > 6 {
            return None;
        }
        let mut steps = self.trail.suffix(count + 1)?.peekable();
        let sample = steps.next()?;
        let start = self.points[at];
        let previous = self.points[at - 1];
        // 短尾本身已连续转向时保留整笔。密集上报的直行小步仍可复核。
        if previous
            .0
            .abs_diff(start.0)
            .max(previous.1.abs_diff(start.1))
            <= 6
        {
            let (forward, bend, _) = turn(self.points[at - 2], previous, start);
            if forward <= 2 * bend.abs() {
                return None;
            }
        }
        // 转向采样可能把 start 推到了原采样点之后。只跳过确实顺着
        // 来向走到它的点，不能把经过收笔点后再返回的回钩一起略掉。
        let mut anchor = sample;
        let mut reached = start == sample;
        while let Some(&p) = steps.peek() {
            let (dot, _, _) = turn(previous, anchor, p);
            let (_, cross, span) = turn(previous, sample, p);
            if dot <= 0
                || cross.abs() >= span
                || p.0.abs_diff(sample.0).max(p.1.abs_diff(sample.1)) >= TRACE_SPACING_PX as u32
            {
                break;
            }
            anchor = p;
            reached |= anchor == start;
            steps.next();
        }
        if !reached {
            return None;
        }
        let (dx, dy) = (self.tip.0.abs_diff(anchor.0), self.tip.1.abs_diff(anchor.1));
        let span = dx.max(dy);
        if !(3..=4).contains(&span) {
            return None;
        }
        let (dot, cross, _) = turn(previous, anchor, self.tip);
        // 单次侧滑最多容许一个采样间距。再远须向来路回拉，
        // 多步移动从第一步就要向回走。
        let first = *steps.peek()?;
        if (span > TRACE_SPACING_PX as u32 && dot >= 0)
            || (steps.len() == 1 && 2 * dot > cross.abs())
            || (steps.len() > 1
                && (2 * dot >= -cross.abs() || turn(previous, anchor, first).0 >= 0))
        {
            return None;
        }
        // 每一步都要沿回拉的主轴前进。允许轻微横向偏差，不能藏住
        // 先横移再竖移的回钩，也不能越过 4 px 再折回。
        let axis = |(x, y): (i32, i32)| if dx > dy { x } else { y };
        let order = axis(self.tip).cmp(&axis(anchor));
        let mut pos = axis(anchor);
        for p in steps {
            let next = axis(p);
            let (_, drift, _) = turn(anchor, self.tip, p);
            if next.cmp(&pos) != order || 2 * drift.abs() > 3 * i64::from(span) {
                return None;
            }
            pos = next;
        }
        let body = &self.points[..=at];
        if path_length(body) + path_length(&[start, anchor])
            > 2 * i64::from(GESTURE_MIN_LENGTH_PX) * FIXED
        {
            return None;
        }
        let variant = self.finish(None, at + 1, anchor).ok()?;
        variant.turn_profile()?;
        Some(variant)
    }

    // 沿整段来向保留采样间距内走得最远的一点。退回采样点或其后方即作废。
    fn track_short_tip(&mut self, last: (i32, i32), point: (i32, i32)) {
        let pending = self.skipped_tip.filter(|(at, _)| *at == self.len);
        let advance = |p| turn(self.origin, last, p).0;
        let distance = advance(point);
        if distance <= 0 {
            if pending.is_some() {
                self.skipped_tip = None;
            }
        } else if pending.is_none_or(|(_, old)| advance(old) < distance)
            && follows_segment(self.origin, &[last], point)
        {
            self.skipped_tip = Some((self.len, point));
        }
    }

    // 仅在常规采样和原有拐点修复都太短时，复核由两条直边组成的整笔。
    // 两边各自沿线前进，距离只计起点、实际经过的尖点和松手点，不累加取整或抖动。
    fn short_corner(&self) -> Option<GestureShape> {
        let (at, corner) = self.skipped_tip.filter(|(i, _)| *i < self.len)?;
        let end = self.len - usize::from(self.points[self.len - 1] == self.tip);
        if !follows_segment(self.origin, &self.points[1..at], corner)
            || !follows_segment(corner, &self.points[at..end], self.tip)
        {
            return None;
        }
        short_stroke::corner_shape([self.origin, corner, self.tip])
    }

    fn finish(
        &self,
        corrected_start: Option<(usize, (i32, i32))>,
        end: usize,
        tip: (i32, i32),
    ) -> Result<GestureShape, GestureShapeError> {
        let start = corrected_start.map_or(0, |(index, _)| index);
        let samples = &self.points[start..end];
        let len = samples.len();
        let mut points = [(0, 0); TRACE_POINTS + 1];
        points[..len].copy_from_slice(samples);
        if let Some((_, pivot)) = corrected_start {
            points[0] = pivot;
        }
        points[len] = tip;
        let points = &mut points[..=len];
        let minimum = i64::from(GESTURE_MIN_LENGTH_PX) * FIXED;
        let total = path_length(points);
        if total < minimum {
            if let Some((index, corner)) = self.clipped.filter(|(i, _)| *i > start && i + 1 < end) {
                // 只替换一个采样点，不把往返抖动累加到长度里，复测仍须达到原门槛。
                points[index - start] = corner;
                if path_length(points) >= minimum {
                    return GestureShape::from_polyline(points);
                }
            }
            // 缩短的松手复核不能再用原来的松手点凑足长度。
            if start == 0 && end == self.len && tip == self.tip {
                return self
                    .short_corner()
                    .or_else(|| self.short.shape(self.started))
                    .ok_or(GestureShapeError::TooShort);
            }
            return Err(GestureShapeError::TooShort);
        }
        if len >= 2 && self.spacing == TRACE_SPACING_PX {
            // 未跨过初始采样间距的末点最多各偏 2 px。短笔归一化会放大这段回拉，
            // 仅在它占全长至少 5% 且去掉它仍足长时，才用上一个采样点收笔。
            let last = points[len - 1];
            if tip != last && turn(points[len - 2], last, tip).0 < 0 {
                let tail = path_length(&points[len - 1..]);
                if tail * 20 >= total && total - tail >= minimum {
                    return GestureShape::from_polyline(&points[..len]);
                }
            }
        }
        GestureShape::from_polyline(points)
    }
}

fn corner_leg((x, y): (i32, i32), (u, v): (i32, i32)) -> (GestureDirection, i64, i64) {
    use GestureDirection::{Down, Left, Right, Up};
    let dx = i64::from(x.abs_diff(u));
    let dy = i64::from(y.abs_diff(v));
    if dx >= dy {
        (if u < x { Left } else { Right }, dx, dy)
    } else {
        (if v < y { Up } else { Down }, dy, dx)
    }
}

fn path_length(points: &[(i32, i32)]) -> i64 {
    let at = |index: usize| (i64::from(points[index].0), i64::from(points[index].1));
    (1..points.len())
        .map(|i| segment_length(at(i - 1), at(i)))
        .sum()
}

/// 相邻两段的点积、叉积和前一段的最大轴向位移。先限幅再相乘，避免极端坐标溢出。
fn turn(a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> (i64, i64, i64) {
    let delta = |x: i32, y: i32| clamp_delta(i64::from(x) - i64::from(y));
    let (dx, dy) = (delta(b.0, a.0), delta(b.1, a.1));
    let (u, v) = (delta(c.0, b.0), delta(c.1, b.1));
    (dx * u + dy * v, dx * v - dy * u, dx.abs().max(dy.abs()))
}

/// 松开时难以区分的候选：按相似度从高到低，至少两项。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GestureChoice {
    ids: [u64; MAX_GESTURE_CHOICES],
    scores: [u16; MAX_GESTURE_CHOICES],
    len: u8,
}

impl GestureChoice {
    pub(crate) fn new(candidates: &[(u64, u16)]) -> Self {
        let mut choice = Self {
            ids: [0; MAX_GESTURE_CHOICES],
            scores: [0; MAX_GESTURE_CHOICES],
            len: candidates.len().min(MAX_GESTURE_CHOICES) as u8,
        };
        for (slot, &(id, score)) in candidates.iter().take(MAX_GESTURE_CHOICES).enumerate() {
            choice.ids[slot] = id;
            choice.scores[slot] = score;
        }
        choice
    }

    /// 候选的绑定标识与相似度（千分比）。
    pub fn candidates(&self) -> impl Iterator<Item = (u64, u16)> + '_ {
        let len = usize::from(self.len);
        self.ids[..len]
            .iter()
            .copied()
            .zip(self.scores[..len].iter().copied())
    }
}
