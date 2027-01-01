//! 让隔离窗口使用真正经过引擎的未命中结果，不接管桌面输入。
use super::*;
use omnitrigger_core::{Engine, InputEvent, InputKind};

fn missed(workspace: &Workspace, id: u64, points: &[(i32, i32)]) -> GestureMiss {
    let binding = workspace.binding(id).unwrap();
    let mut engine = Engine::new(vec![binding.spec.clone()]).unwrap();
    let middle = Button::Mouse(MouseButton::Middle);
    let event = |kind| InputEvent {
        kind,
        injected: false,
    };
    engine.pointer_moved(points[0], 0);
    assert!(engine.process_at(event(InputKind::Down(middle)), 1).consume);
    for &point in &points[1..] {
        assert!(engine.pointer_moved(point, 20).triggered.is_empty());
    }
    let up = engine.process_at(event(InputKind::Up(middle)), 20);
    assert!(up.consume && up.triggered.is_empty() && up.replay.is_empty());
    engine.take_gesture_miss().unwrap()
}

pub(in crate::reflex_home::gestures) fn prepare(
    v: &mut Workspace,
    paste: u64,
    cx: &mut Context<Workspace>,
) {
    let miss = missed(
        v,
        paste,
        &[(0, 0), (10, 20), (20, 0), (20, 2), (22, 2), (22, 4)],
    );
    assert_eq!(miss.ending(), GestureEnding::Hook);
    let now = Instant::now();
    let last = &mut v.home.recent_gesture;
    assert!(last.update(Some((now, miss.clone())), now));
    assert!(!last.update(None, now + RETAIN - Duration::from_millis(1)));
    assert!(last.update(None, now + RETAIN));
    assert!(!last.update(Some((now, miss.clone())), now + RETAIN));
    assert!(last.latest.is_none());
    last.update(Some((now, miss.clone())), now);
    let old = last.latest.clone().unwrap();
    last.update(Some((now, miss.clone())), now);
    v.review_or_dismiss_miss(&old, true, cx);
    assert!(v.home.practice.is_none());
    let current = v.home.recent_gesture.latest.clone().unwrap();
    v.review_or_dismiss_miss(&current, false, cx);
    assert!(v.home.recent_gesture.latest.is_none());
    v.home.recent_gesture.update(Some((now, miss.clone())), now);
    open(v, cx);
    v.reset_gesture_misses(None);
    assert!(v.home.practice.is_none());
    v.home.recent_gesture.update(Some((now, miss)), now);
    assert!(v.recent_gesture_entry(cx).is_some());
    cx.notify();
}

pub(in crate::reflex_home::gestures) fn open(v: &mut Workspace, cx: &mut Context<Workspace>) {
    let pending = v.home.recent_gesture.latest.clone().unwrap();
    v.review_or_dismiss_miss(&pending, true, cx);
    assert!(v.home.recent_gesture.latest.is_none());
    assert!(v.reviewing_gesture_miss());
}

pub(in crate::reflex_home::gestures) fn load_for_addition(
    v: &mut Workspace,
    paste: u64,
    cx: &mut Context<Workspace>,
) {
    let miss = missed(v, paste, &[(0, 0), (4, 100), (100, 0)]);
    let now = Instant::now();
    v.home.recent_gesture.update(Some((now, miss)), now);
    open(v, cx);
}
