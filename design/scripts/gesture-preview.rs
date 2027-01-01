//! 仅向纯 Rust 引擎回放轨迹。固定编号只用于展示，不接入系统输入或动作服务。
use omnitrigger_core::{
    Activation, Button, Engine, GESTURE_ACCEPT, GestureShape, GestureTrace, InputEvent, InputKind,
    MouseButton, TriggerSpec,
};
use std::io::{self, BufRead};

const MIDDLE: Button = Button::Mouse(MouseButton::Middle);
const EXAMPLES: [&[(i32, i32)]; 3] = [
    &[
        (70, 8),
        (48, 0),
        (20, 6),
        (4, 27),
        (0, 50),
        (5, 77),
        (22, 95),
        (50, 100),
        (70, 92),
    ],
    &[(0, 0), (50, 100), (100, 0)],
    &[(200, 100), (0, 100), (0, 0)],
];

fn main() {
    // 开发服务已限制请求大小，只将校验过的十进制整数对送到标准输入。
    let points: Vec<_> = io::stdin()
        .lock()
        .lines()
        .take(2048)
        .map(|line| {
            let line = line.unwrap();
            let (x, y) = line.split_once(' ').unwrap();
            (x.parse::<i32>().unwrap(), y.parse::<i32>().unwrap())
        })
        .collect();
    let templates = EXAMPLES.map(|p| GestureShape::from_polyline(p).unwrap());
    let specs = templates.iter().enumerate().map(|(i, &shape)| TriggerSpec {
        id: i as u64 + 1,
        activation: Activation::Gesture {
            button: MIDDLE,
            shape,
        },
        held: vec![],
        conditions: vec![],
        process_scope: Default::default(),
        pointer_scope: Default::default(),
        keyboard: Default::default(),
        wheel: Default::default(),
    });
    let mut engine = Engine::new(specs.collect()).unwrap();
    let input = |kind| InputEvent {
        kind,
        injected: false,
    };
    let mut trace = GestureTrace::new(points[0]);
    // 试画只提供几何位置，不模拟起笔超时。
    engine.pointer_moved(points[0], 0);
    engine.process_at(input(InputKind::Down(MIDDLE)), 0);
    for &point in &points[1..] {
        trace.push(point);
        engine.pointer_moved(point, 0);
    }
    let result = engine.process_at(input(InputKind::Up(MIDDLE)), 0);
    let Ok((drawn, retries)) = trace.shape_with_retries() else {
        println!("short 0");
        return;
    };
    // 仅由引擎决定是否命中。重算分数只用于网页反馈，不推断动作。
    let direct = templates.map(|t| trace.ending().score(&t, &drawn));
    if let [id] = result.triggered[..] {
        let index = id as usize - 1;
        let score = std::iter::once(direct[index])
            .chain(retries.map(|retry| retry.score(&templates[index])))
            .find(|&score| score >= GESTURE_ACCEPT)
            .unwrap_or(direct[index]);
        println!("{} {score}", ["copy", "paste", "backspace"][index]);
    } else if let Some(choice) = engine.take_gesture_choice() {
        println!("choice {}", choice.candidates().next().unwrap().1);
    } else {
        let reason = if trace.started() { "miss" } else { "small" };
        println!("{reason} {}", direct.into_iter().max().unwrap());
    }
}
