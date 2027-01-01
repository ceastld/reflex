//! 指定手势的中键练习。只有在画板内开始的中键按压才由这里接管。
use super::*;
use omnitrigger_core::{GestureTrace, GESTURE_START_MS, SMALL_VERTICAL_LIMIT};

pub(super) const MIDDLE: Button = Button::Mouse(MouseButton::Middle);

#[derive(Default)]
pub(super) struct Capture {
    // 取消试画后仍要消费已接管的中键释放。
    owned: bool,
    // 中键滚动中断笔画后，余下滚动仍属于原画板。失焦、注销或暂停会立即解除。
    token: Option<u64>,
    drawing: Option<Stroke>,
}

struct Stroke {
    trace: Box<GestureTrace>,
    wheel_motion: u32,
    deadline: u64,
    late: bool,
}

impl Capture {
    pub(super) fn cancel(&mut self) {
        self.token = None;
        self.drawing = None;
    }

    pub(super) fn origin(&self) -> Option<(i32, i32)> {
        self.drawing.as_ref().map(|s| s.trace.origin())
    }
}

impl ThreadState {
    // 在更新物理按住集合前检查起笔。仍由原有路径维护按住集合和消费记录。
    pub(super) fn practice_input(
        &mut self,
        kind: Option<InputKind>,
        pointer: Option<(i32, i32)>,
        now_ms: u64,
    ) -> bool {
        if !self.practice.owned {
            if kind != Some(InputKind::Down(MIDDLE))
                || !self.enabled
                || self.recording.is_some()
                || !self.physical_held.is_empty()
                || self.owned_press.contains(&MIDDLE)
                || self.recording_consumed.contains(&MIDDLE)
                || self.failure_draining.contains(&MIDDLE)
            {
                return false;
            }
            let Some(origin) = pointer else { return false };
            let Some(token) = self.pointer.practice.hit(self.foreground, origin) else {
                return false;
            };
            self.practice.owned = true;
            self.practice.token = Some(token);
            self.practice.drawing = Some(Stroke {
                trace: Box::new(GestureTrace::new(origin)),
                wheel_motion: 0,
                deadline: now_ms.saturating_add(u64::from(GESTURE_START_MS)),
                late: false,
            });
            return true;
        }

        if self
            .practice
            .token
            .is_some_and(|token| !self.pointer.practice.current(token))
        {
            self.practice.cancel();
        }
        if let (Some(stroke), Some(point)) = (&mut self.practice.drawing, pointer) {
            // 起笔时限按上一个坐标判定。松手包可以带来首次起步或最后一段。
            stroke.late |= !stroke.trace.started() && now_ms >= stroke.deadline;
            stroke.trace.push(point);
        }
        match kind {
            Some(InputKind::Down(MIDDLE)) => true,
            Some(InputKind::Up(MIDDLE)) => {
                self.practice.owned = false;
                if let Some(session) = self.recording.as_mut() {
                    session.preexisting.remove(&MIDDLE);
                }
                self.failure_draining.remove(&MIDDLE);
                let (Some(stroke), Some(point), Some(token)) = (
                    self.practice.drawing.take(),
                    pointer,
                    self.practice.token.take(),
                ) else {
                    return true;
                };
                if self.pointer.practice.hit(self.foreground, point) != Some(token) {
                    return true;
                }
                if let Some(trail) = self.gesture_trail.as_mut() {
                    trail.observe(MIDDLE, stroke.trace.origin(), point, true);
                    trail.finish(true, kind);
                }
                self.notify(BackendEvent::GesturePractice {
                    token,
                    released_at: Instant::now(),
                    trace: stroke.trace,
                    late: stroke.late,
                });
                true
            }
            Some(InputKind::Wheel { axis, delta }) if self.practice.token.is_some() => {
                if let Some(stroke) = &mut self.practice.drawing {
                    stroke.wheel_motion = stroke.wheel_motion.saturating_add(delta.unsigned_abs());
                    if delta != 0
                        && (axis != Axis::Vertical
                            || !stroke.trace.started()
                            || stroke.wheel_motion >= SMALL_VERTICAL_LIMIT)
                    {
                        self.practice.drawing = None;
                    }
                }
                true
            }
            Some(_) => {
                // 其他按键打断练习，仍交给原来的处理路径。
                self.practice.cancel();
                false
            }
            None => false,
        }
    }
}
