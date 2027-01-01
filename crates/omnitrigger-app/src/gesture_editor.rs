//! 手势形状编辑：在面板中按住左键绘制，所画轨迹经与运行时相同的规则化为形状模板。

use std::{
    cell::Cell,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gpui::{
    canvas, div, fill, point, prelude::*, px, size, Bounds, Context, Div, Hsla, PathBuilder,
    Pixels, Point, Size, Window,
};
use omnitrigger_core::{
    GestureCorrection, GestureEnding, GestureShape, GestureTrace, GESTURE_START_MS,
};
use omnitrigger_windows::GesturePracticePad;

use crate::theme::{self, hsla, rgb};
use crate::{caption, TriggerMode, Workspace};

/// 绘制面板只保留有限的轨迹点用于显示，形状本身不依赖这些点。
const TRAIL_LIMIT: usize = 600;
const PAD_HEIGHT: f32 = 150.;
/// 面板中显示已保存形状时较长一边的长度。
const SHAPE_EXTENT: f32 = 96.;

#[derive(Clone, Copy)]
pub(crate) enum PadInput {
    Start(Point<Pixels>, f32),
    Move(Point<Pixels>, f32),
    // 在画板内抬起时带上最后坐标。画板外中断编辑时只结束已有笔迹。
    End(Option<(Point<Pixels>, f32)>),
    Cancel,
}

#[derive(Clone, Copy)]
enum Pad {
    Editor,
    Review,
}

impl Pad {
    fn interrupted(self) -> PadInput {
        match self {
            Self::Editor => PadInput::End(None),
            Self::Review => PadInput::Cancel,
        }
    }

    fn dispatch(self, workspace: &mut Workspace, input: PadInput, cx: &mut Context<Workspace>) {
        match self {
            Self::Review => workspace.review_gesture_input(input, cx),
            Self::Editor => workspace.edit_gesture_input(input, cx),
        }
    }
}

/// 归一化后会丢失起笔距离和时间。只有试画需要判断这一笔能否触发。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StrokeStart {
    #[default]
    Normal,
    CompactArc,
    TooSmall,
    Late,
}

#[derive(Default)]
pub(crate) struct GestureDraft {
    pub(crate) shape: Option<GestureShape>,
    pub(crate) start: StrokeStart,
    /// 采样间隔内的收笔只参与试画，不写入模板。
    pub(crate) ending: GestureEnding,
    review_deadline: Option<Instant>,
    /// 仅供试画未命中时复核，编辑和保存仍使用 shape。
    pub(crate) corrections: Vec<GestureCorrection>,
    trace: Option<GestureTrace>,
    /// 相对绘制面板左上角的轨迹点；面板随布局移动或滚动时轨迹跟随。
    trail: Vec<Point<Pixels>>,
    too_short: bool,
    /// 面板左上角在窗口中的位置，每帧布局后更新。
    pad_origin: Rc<Cell<Point<Pixels>>>,
}

impl GestureDraft {
    pub(crate) fn load(&mut self, shape: Option<GestureShape>) {
        *self = Self {
            shape,
            ..Self::default()
        };
    }

    pub(crate) fn is_drawing(&self) -> bool {
        self.trace.is_some()
    }

    pub(crate) fn too_short(&self) -> bool {
        self.too_short
    }

    /// 试画只展示本次结果。编辑器重画失败时仍保留已有模板。
    pub(crate) fn input(&mut self, input: PadInput) -> bool {
        self.input_at(input, Instant::now())
    }

    fn input_at(&mut self, input: PadInput, now: Instant) -> bool {
        match input {
            PadInput::Start(..) => {
                self.shape = None;
                self.start = StrokeStart::Normal;
                self.review_deadline =
                    Some(now + Duration::from_millis(u64::from(GESTURE_START_MS)));
            }
            PadInput::Move(..) | PadInput::End(_) => {
                // 引擎先处理超时，再接收本次坐标。及时起笔后，收笔没有时限。
                if self.review_deadline.is_some_and(|deadline| now >= deadline)
                    && self.trace.as_ref().is_some_and(|trace| !trace.started())
                {
                    self.start = StrokeStart::Late;
                }
            }
            PadInput::Cancel if self.is_drawing() => self.start = StrokeStart::Normal,
            PadInput::Cancel => {}
        }
        let changed = self.draw(input);
        if !self.is_drawing() {
            self.review_deadline = None;
        }
        changed
    }

    fn local(&self, position: Point<Pixels>) -> Point<Pixels> {
        let origin = self.pad_origin.get();
        point(position.x - origin.x, position.y - origin.y)
    }

    fn sample(&mut self, position: Point<Pixels>, scale: f32, last: bool) -> bool {
        let Some(trace) = self.trace.as_mut() else {
            return false;
        };
        trace.push(physical(position, scale));
        let local = self.local(position);
        let at_limit = self.trail.len() >= TRAIL_LIMIT;
        if let Some(tip) = self.trail.last_mut() {
            let (dx, dy) = (f32::from(local.x - tip.x), f32::from(local.y - tip.y));
            if dx * dx + dy * dy < 4. || at_limit {
                if last {
                    *tip = local;
                }
                return last;
            }
        }
        self.trail.push(local);
        true
    }

    fn clear_stroke(&mut self) {
        self.ending = GestureEnding::Normal;
        self.corrections.clear();
        self.trail.clear();
        self.too_short = false;
    }

    /// 中键轨迹由监听端按物理坐标采集，起笔是否超时也以当时的事件为准。
    pub(crate) fn finish_middle(&mut self, trace: GestureTrace, late: bool) {
        self.clear_stroke();
        self.trace = None;
        self.review_deadline = None;
        self.shape = None;
        self.start = if late {
            StrokeStart::Late
        } else {
            StrokeStart::Normal
        };
        self.finish_trace(trace, true);
    }

    fn finish_trace(&mut self, trace: GestureTrace, review: bool) {
        let result = if self.start == StrokeStart::Late {
            trace.shape()
        } else if !review || trace.started() {
            trace.shape_with_retries().map(|(shape, retries)| {
                self.corrections.extend(retries);
                shape
            })
        } else if let Some(shape) = trace.compact_candidate() {
            self.start = StrokeStart::CompactArc;
            Ok(shape)
        } else {
            self.start = StrokeStart::TooSmall;
            trace.shape()
        };
        match result {
            Ok(shape) => {
                self.shape = Some(shape);
                self.ending = trace.ending();
            }
            Err(_) => self.too_short = true,
        }
    }

    /// 采样全部交给核心。只有画板可见状态变化时才请求重绘。
    fn draw(&mut self, input: PadInput) -> bool {
        match input {
            PadInput::Start(position, scale) => {
                self.clear_stroke();
                let local = self.local(position);
                self.trace = Some(GestureTrace::new(physical(position, scale)));
                self.trail.push(local);
            }
            PadInput::Move(position, scale) => return self.sample(position, scale, false),
            PadInput::End(release) => {
                if let Some((position, scale)) = release {
                    self.sample(position, scale, true);
                }
                let Some(trace) = self.trace.take() else {
                    return false;
                };
                self.finish_trace(trace, self.review_deadline.is_some());
            }
            PadInput::Cancel => {
                if self.trace.take().is_none() {
                    return false;
                }
                self.trail.clear();
            }
        }
        true
    }
}

/// 轨迹长度下限以物理像素定义；面板坐标按窗口缩放换算后再记录，与运行时一致。
fn physical(position: Point<Pixels>, scale: f32) -> (i32, i32) {
    (
        (f32::from(position.x) * scale).round() as i32,
        (f32::from(position.y) * scale).round() as i32,
    )
}

fn practice_bounds(
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    viewport: Size<Pixels>,
    scale: f32,
) -> [i32; 4] {
    let visible = bounds
        .intersect(&mask)
        .intersect(&Bounds::new(Point::default(), viewport));
    // 物理坐标取整数，左上包含、右下不包含。小于一个像素的交集可能没有可用落点。
    let rect = [
        visible.left(),
        visible.top(),
        visible.right(),
        visible.bottom(),
    ]
    .map(|p| (f32::from(p) * scale).ceil() as i32);
    if rect[0] < rect[2] && rect[1] < rect[3] {
        rect
    } else {
        [0; 4]
    }
}

fn stroke(points: &[Point<Pixels>], width: f32, color: Hsla, window: &mut Window) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(*first);
    for point in rest {
        builder.line_to(*point);
    }
    // 退化的路径无法细分；跳过这一笔。
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// 末端箭头：以 `tip` 为尖端、沿 `direction` 方向的两条短线。
fn arrow_head(
    tip: Point<Pixels>,
    direction: (f32, f32),
    length: f32,
    width: f32,
    color: Hsla,
    window: &mut Window,
) {
    let (dx, dy) = direction;
    // 两翼相对反方向各偏转约 35°。
    let (cos, sin) = (0.819, 0.574);
    let wing = |sign: f32| {
        let (bx, by) = (-dx * cos + sign * dy * sin, -dy * cos - sign * dx * sin);
        point(tip.x + px(bx * length), tip.y + px(by * length))
    };
    stroke(&[wing(1.), tip, wing(-1.)], width, color, window);
}

fn start_dot(center: Point<Pixels>, diameter: f32, color: Hsla, window: &mut Window) {
    let dot = px(diameter);
    window.paint_quad(
        fill(
            Bounds::new(
                point(center.x - dot / 2., center.y - dot / 2.),
                size(dot, dot),
            ),
            color,
        )
        .corner_radii(dot / 2.),
    );
}

/// 画一条带起点与末端箭头的轨迹；末端走向取稍远的一点，避免被末端抖动带偏。
fn paint_route(
    points: &[Point<Pixels>],
    width: f32,
    color: Hsla,
    start_color: Hsla,
    arrow: bool,
    window: &mut Window,
) {
    stroke(points, width, color, window);
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return;
    };
    start_dot(first, width * 2.4, start_color, window);
    if !arrow {
        return;
    }
    let reach = (width * 4.).max(6.);
    let back = points.iter().rev().find(|position| {
        let (dx, dy) = (
            f32::from(last.x - position.x),
            f32::from(last.y - position.y),
        );
        dx * dx + dy * dy >= reach * reach
    });
    if let Some(back) = back {
        let (dx, dy) = (f32::from(last.x - back.x), f32::from(last.y - back.y));
        let length = (dx * dx + dy * dy).sqrt();
        arrow_head(
            last,
            (dx / length, dy / length),
            width * 3.2,
            width,
            color,
            window,
        );
    }
}

/// 把归一化形状放到以 `center` 为中心、较长一边为 `extent` 的范围内。
fn place(shape: &GestureShape, center: Point<Pixels>, extent: f32) -> Vec<Point<Pixels>> {
    let scale = extent / 2000.;
    shape
        .points()
        .iter()
        .map(|&(x, y)| {
            point(
                center.x + px(f32::from(x) * scale),
                center.y + px(f32::from(y) * scale),
            )
        })
        .collect()
}

/// 手势形状的小图标：带起点与末端箭头的轨迹缩略图。
pub(crate) fn shape_icon(shape: GestureShape, extent: f32, color: Hsla) -> impl IntoElement {
    route_icon(shape, extent, (extent / 11.).max(1.4), color, color)
}

/// 核对图比键帽更大，保留细线和对比鲜明的起点，便于辨认轨迹方向。
pub(crate) fn review_icon(shape: GestureShape, extent: f32, color: Hsla) -> impl IntoElement {
    route_icon(
        shape,
        extent,
        (extent / 16.).clamp(2., 2.8),
        color,
        hsla(theme::TEXT, 1.),
    )
}

fn route_icon(
    shape: GestureShape,
    extent: f32,
    width: f32,
    color: Hsla,
    start_color: Hsla,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // 四周留出线宽与箭头的余量。
            let points = place(&shape, bounds.center(), extent - width * 5.);
            paint_route(&points, width, color, start_color, true, window);
        },
    )
    .size(px(extent))
    .flex_none()
}

impl Workspace {
    /// 已切到手势方式但尚未画出形状；此时只等待绘制，不按错误提示。
    pub(crate) fn awaiting_gesture(&self) -> bool {
        self.trigger_mode == TriggerMode::Gesture && self.gesture_draft.shape.is_none()
    }

    fn edit_gesture_input(&mut self, input: PadInput, cx: &mut Context<Self>) {
        if !self.gesture_draft.draw(input) {
            return;
        }
        if matches!(input, PadInput::End(_)) && !self.gesture_draft.too_short() {
            self.error = None;
            self.set_trigger_mode(TriggerMode::Gesture, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn gesture_fields(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.gesture_draft.pad(Pad::Editor, None, cx))
            .child(caption(
                "按住鼠标键画出相似轨迹后松开触发，不移动仍是原点击",
            ))
            .child(caption("多个手势同样相似时，在指针旁列出候选供选择"))
    }
}

impl GestureDraft {
    pub(crate) fn review_pad(
        &self,
        middle: Option<Weak<GesturePracticePad>>,
        cx: &mut Context<Workspace>,
    ) -> Div {
        div()
            .w_full()
            .flex_none()
            .child(self.pad(Pad::Review, middle, cx))
    }

    fn pad(
        &self,
        pad: Pad,
        middle: Option<Weak<GesturePracticePad>>,
        cx: &mut Context<Workspace>,
    ) -> gpui::Stateful<Div> {
        let (id, initial, repeat) = match pad {
            Pad::Editor => ("gesture-pad", "按住左键在此绘制手势", "重新绘制可替换"),
            Pad::Review if middle.is_some() => {
                ("review-gesture-pad", "按住中键或左键试画", "可重复试画")
            }
            Pad::Review => ("review-gesture-pad", "按住左键试画", "可重复试画"),
        };
        let drawing = self.is_drawing();
        let trail = self.trail.clone();
        let shape = self.shape;
        let origin = Rc::clone(&self.pad_origin);
        let color = hsla(
            if self.too_short {
                theme::RECORD
            } else {
                theme::ACCENT
            },
            if self.too_short { 0.9 } else { 1. },
        );
        let start_color = hsla(theme::TEXT_SOFT, 1.);
        let idle = !drawing && trail.is_empty() && shape.is_none();
        let (hint, hint_color) = if drawing {
            ("松开左键完成", theme::TEXT_MUTED)
        } else if self.too_short {
            ("太短了，请画长一些", theme::RECORD)
        } else if shape.is_none() {
            (initial, theme::TEXT_MUTED)
        } else {
            (repeat, theme::TEXT_FAINT)
        };
        let footer = div()
            .absolute()
            .left(px(12.))
            .right(px(12.))
            .bottom(px(9.))
            .flex()
            .items_center()
            .justify_end()
            // 面板空白时提示居中；有图形或轨迹时让到右下角。
            .when(idle, |el| el.top(px(9.)).justify_center())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(hint_color))
                    .child(hint),
            );
        div()
            .id(id)
            .relative()
            .w_full()
            .h(px(PAD_HEIGHT))
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(rgb(if drawing {
                theme::ACCENT
            } else {
                theme::ACCENT_LINE
            }))
            .bg(hsla(theme::ACCENT, if drawing { 0.07 } else { 0.04 }))
            .cursor_crosshair()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, _, _| origin.set(bounds.origin),
                    move |bounds, _, window, _| {
                        if let Some(handle) = middle.and_then(|pad| pad.upgrade()) {
                            handle.set_bounds(practice_bounds(
                                bounds,
                                window.content_mask().bounds,
                                window.viewport_size(),
                                window.scale_factor(),
                            ));
                        }
                        if !trail.is_empty() {
                            let points: Vec<_> = trail
                                .iter()
                                .map(|position| {
                                    point(
                                        bounds.origin.x + position.x,
                                        bounds.origin.y + position.y,
                                    )
                                })
                                .collect();
                            paint_route(&points, 3., color, start_color, !drawing, window);
                        } else if let Some(shape) = shape {
                            // 没有手绘轨迹（载入已保存的手势）时显示保存的形状。
                            let points = place(&shape, bounds.center(), SHAPE_EXTENT);
                            paint_route(&points, 2.5, color, start_color, true, window);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(footer)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    pad.dispatch(
                        this,
                        PadInput::Start(event.position, window.scale_factor()),
                        cx,
                    )
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, window, cx| {
                    let input = if event.pressed_button == Some(gpui::MouseButton::Left) {
                        PadInput::Move(event.position, window.scale_factor())
                    } else {
                        pad.interrupted()
                    };
                    pad.dispatch(this, input, cx);
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseUpEvent, window, cx| {
                    pad.dispatch(
                        this,
                        PadInput::End(Some((event.position, window.scale_factor()))),
                        cx,
                    )
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(move |this, _: &gpui::MouseUpEvent, _, cx| {
                    pad.dispatch(this, pad.interrupted(), cx)
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_and_left_reviews_keep_the_same_stroke_and_recognition_state() {
        let release = &[(0, 0), (8, 14), (16, 0), (16, 4)][..];
        let tilted = &[(109, 8), (12, 39), (0, 0)];
        let hook = &[(0, 0), (10, 20), (20, 0), (20, 2), (22, 2), (22, 4)];
        let compact = &[
            (10, 4),
            (7, 0),
            (3, 0),
            (0, 4),
            (0, 9),
            (4, 13),
            (9, 13),
            (12, 12),
        ];
        let small = &[(10, 3), (7, 0), (0, 0), (0, 9), (3, 11), (8, 11), (11, 9)];
        let down = Instant::now();
        let at = |(x, y): (i32, i32)| point(px(x as f32), px(y as f32));
        let mut middle = GestureDraft::default();
        // 收到实键轨迹时，先前的左键绘制不能继续接收移动或遮住新结果。
        middle.input_at(PadInput::Start(at((10, 20)), 1.), down);
        for (points, expected) in [
            (release, StrokeStart::Normal),
            (tilted, StrokeStart::Normal),
            (tilted, StrokeStart::Late),
            (hook, StrokeStart::Normal),
            (&[(0, 0), (16, 0)], StrokeStart::Normal),
            (compact, StrokeStart::CompactArc),
            (small, StrokeStart::TooSmall),
            (release, StrokeStart::Late),
        ] {
            let late = expected == StrokeStart::Late;
            let now = if late {
                down + Duration::from_millis(u64::from(GESTURE_START_MS))
            } else {
                down
            };
            let mut left = GestureDraft::default();
            let mut trace = GestureTrace::new(points[0]);
            left.input_at(PadInput::Start(at(points[0]), 1.), down);
            let (&end, moves) = points[1..].split_last().unwrap();
            for &p in moves {
                trace.push(p);
                left.input_at(PadInput::Move(at(p), 1.), now);
            }
            trace.push(end);
            left.input_at(PadInput::End(Some((at(end), 1.))), now);
            let full = trace.shape().ok();
            middle.finish_middle(trace, late);
            assert_eq!(middle.start, expected);
            assert_eq!(middle.shape, full);
            assert_eq!(middle.too_short(), full.is_none());
            assert_eq!(middle.shape, left.shape);
            assert_eq!(middle.start, left.start);
            assert_eq!(middle.ending, left.ending);
            assert_eq!(middle.corrections, left.corrections);
            if points == tilted {
                assert_eq!(middle.corrections.len(), if late { 0 } else { 2 });
            }
            assert!(
                middle.trail.is_empty() && !middle.is_drawing() && middle.review_deadline.is_none()
            );
        }
    }

    #[test]
    fn middle_pad_uses_only_visible_physical_client_pixels() {
        let viewport = size(px(100.), px(80.));
        let pad = Bounds::new(point(px(-10.), px(8.25)), size(px(100.), px(100.)));
        let mask = Bounds::new(point(px(10.5), px(-20.)), size(px(120.), px(110.)));
        assert_eq!(
            practice_bounds(pad, mask, viewport, 1.5),
            [16, 13, 135, 120]
        );
        let below = Bounds::new(point(px(0.), px(80.)), viewport);
        assert_eq!(practice_bounds(below, mask, viewport, 1.5), [0; 4]);
        let hidden = Bounds::new(point(px(95.), px(0.)), viewport);
        assert_eq!(practice_bounds(pad, hidden, viewport, 1.), [0; 4]);
    }

    #[test]
    fn review_records_physical_motion_but_draws_relative_to_the_pad() {
        let mut draft = GestureDraft::default();
        draft.pad_origin.set(point(px(80.), px(20.)));
        let start = point(px(90.), px(30.));
        let end = point(px(110.), px(30.));
        assert!(!draft.input(PadInput::Move(end, 2.)));
        assert!(!draft.input(PadInput::End(Some((end, 2.)))));
        assert!(draft.input(PadInput::Start(start, 2.)));
        assert!(draft.is_drawing());
        assert!(!draft.input(PadInput::Move(start, 2.)));
        assert!(draft.input(PadInput::Move(end, 2.)));
        assert_eq!(
            draft.trail,
            [point(px(10.), px(10.)), point(px(30.), px(10.))]
        );
        assert!(draft.input(PadInput::End(Some((end, 2.)))));
        let right = GestureShape::from_polyline(&[(0, 0), (40, 0)]).unwrap();
        assert_eq!(draft.shape, Some(right));
        assert!(!draft.is_drawing() && !draft.too_short());
        assert!(!draft.input(PadInput::Cancel));
        assert_eq!(draft.shape, Some(right));

        // 重画同一段逻辑距离，物理长度不足时不能沿用上一笔的匹配结果。
        assert!(draft.input(PadInput::Start(start, 1.)));
        assert!(draft.shape.is_none());
        assert!(draft.input(PadInput::Move(end, 1.)));
        assert!(draft.input(PadInput::End(Some((end, 1.)))));
        assert!(draft.too_short() && draft.shape.is_none());
    }

    #[test]
    fn review_times_only_the_first_physical_displacement_including_release() {
        let mut pad = GestureDraft::default();
        let down = Instant::now();
        let deadline = down + Duration::from_millis(u64::from(GESTURE_START_MS));
        let before = deadline - Duration::from_millis(1);
        let at = |x| point(px(x), px(0.));
        let start = PadInput::Start(at(0.), 2.);
        let end = PadInput::End(Some((at(20.), 2.)));
        for (when, expected) in [(before, StrokeStart::Normal), (deadline, StrokeStart::Late)] {
            pad.input_at(start, down);
            pad.input_at(end, when);
            assert!(pad.shape.is_some());
            assert_eq!(pad.start, expected);
        }
        for (distance, expected) in [(5., StrokeStart::Late), (6., StrokeStart::Normal)] {
            pad.input_at(start, down);
            pad.input_at(PadInput::Move(at(distance), 2.), before);
            pad.input_at(PadInput::Move(at(12.), 2.), deadline);
            pad.input_at(end, deadline + Duration::from_secs(2));
            assert_eq!(pad.start, expected);
        }
        pad.input_at(start, down);
        pad.input_at(PadInput::Move(at(20.), 2.), deadline);
        pad.input_at(PadInput::Cancel, deadline);
        assert_eq!(pad.start, StrokeStart::Normal);
        assert!(pad.shape.is_none());
    }

    #[test]
    fn release_completes_the_corner_even_without_a_final_move() {
        let mut editor = GestureDraft::default();
        let start = point(px(30.), px(20.));
        let corner = point(px(19.), px(20.));
        let end = point(px(19.), px(15.));
        assert!(editor.draw(PadInput::Start(start, 2.)));
        assert!(editor.draw(PadInput::Move(corner, 2.)));
        assert!(editor.draw(PadInput::End(Some((end, 2.)))));
        assert_eq!(editor.trail, [start, corner, end]);
        let shape = GestureShape::from_polyline(&[(22, 10), (0, 10), (0, 0)]).unwrap();
        assert_eq!(editor.shape, Some(shape));
        assert!(!editor.draw(PadInput::End(Some((start, 2.)))));
        assert_eq!(editor.shape, Some(shape));
    }

    #[test]
    fn interruption_cancels_review_but_finishes_the_editor_stroke() {
        let mut review = GestureDraft::default();
        let mut editor = GestureDraft::default();
        let start = PadInput::Start(point(px(10.), px(10.)), 1.);
        let down = PadInput::Move(point(px(10.), px(100.)), 1.);
        for input in [start, down] {
            assert!(review.input(input));
            assert!(editor.draw(input));
        }
        assert!(review.input(Pad::Review.interrupted()));
        assert!(review.shape.is_none() && review.trail.is_empty());
        assert!(!review.too_short() && !review.is_drawing());
        assert!(!review.input(PadInput::End(None)));

        assert!(editor.draw(Pad::Editor.interrupted()));
        let valid = editor.shape.unwrap();
        assert!(editor.draw(start));
        assert!(editor.draw(PadInput::End(None)));
        assert!(editor.too_short());
        assert_eq!(editor.shape, Some(valid));
        for input in [
            start,
            down,
            PadInput::End(Some((point(px(10.), px(100.)), 1.))),
        ] {
            assert!(review.input(input));
        }
        assert_eq!(review.shape, Some(valid));
        assert!(!review.too_short());
    }

    #[test]
    fn shapes_are_placed_inside_the_requested_extent() {
        let shape = GestureShape::from_polyline(&[(0, 0), (300, 0), (300, 120)]).unwrap();
        let center = point(px(100.), px(60.));
        let points = place(&shape, center, 80.);
        assert_eq!(points.len(), omnitrigger_core::GESTURE_SHAPE_POINTS);
        for position in &points {
            assert!((f32::from(position.x) - 100.).abs() <= 40.01);
            assert!((f32::from(position.y) - 60.).abs() <= 40.01);
        }
        assert!((f32::from(points[0].x) - 60.).abs() < 0.1);
    }

    #[test]
    fn panel_positions_are_converted_to_physical_pixels() {
        assert_eq!(physical(point(px(10.), px(20.4)), 1.5), (15, 31));
    }
}
