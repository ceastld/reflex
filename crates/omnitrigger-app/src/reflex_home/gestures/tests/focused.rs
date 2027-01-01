use super::*;

#[test]
fn preview_keeps_global_competitors_but_skips_disjoint_apps_and_other_buttons() {
    let mut editor = gesture("middle", 850);
    editor["process_scope"] = json!({"allow":["editor.exe"]});
    let mut browser = gesture("middle", 1000);
    browser["process_scope"] = json!({"allow":["Chrome.EXE"]});
    let global = gesture("middle", 950);
    let mut preview = draft(vec![editor, browser, global, gesture("right", 1000)]);
    let [target, other_app, shared, other_button] = preview.ids[..] else {
        panic!("夹具应包含四个手势");
    };
    let round = practice::Round::new(preview.after(target).unwrap().clone());
    let ids = |p: &Preview, r: Option<&practice::Round>| {
        candidates(Some(p), &[], r)
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&preview, None),
        [target, other_app, shared, other_button]
    );
    assert_eq!(ids(&preview, Some(&round)), [target, shared]);
    assert!(round.accepts(preview.after(shared).unwrap()));
    assert!(!round.accepts(preview.after(other_app).unwrap()));
    assert!(!round.accepts(preview.after(other_button).unwrap()));
    // 未改动的全局手势不应混入预览练习。
    preview.ids.retain(|&id| id != shared);
    assert_eq!(ids(&preview, Some(&round)), [target]);
}

#[test]
fn an_unrelated_alias_cannot_supply_the_missed_stroke_hint() {
    let preview = draft(vec![gesture("middle", 600), gesture("right", 699)]);
    let round = practice::Round::new(preview.after(preview.ids[0]).unwrap().clone());
    let feedback = round.miss(
        templates(Some(&preview), &[]),
        &right(),
        GestureEnding::Normal,
    );
    assert!(feedback.text.contains("60.0%"));
}

pub(super) fn check(v: &mut Workspace, paste: u64, cx: &mut Context<Workspace>) {
    let saved = v.triggers.bindings().to_vec();
    let copy = saved
        .iter()
        .find(|b| b.message == "复制" && enabled(b))
        .unwrap();
    let extra = saved.iter().map(|b| b.spec.id).max().unwrap() + 1;
    let with_extra = |source: &Binding, mouse, held, route: [[i32; 2]; 3]| {
        let mut binding = source.clone();
        binding.spec.id = extra;
        binding.spec.held = held;
        binding.spec.activation = Activation::Gesture {
            button: Button::Mouse(mouse),
            shape: GestureShape::from_polyline(&route.map(|[x, y]| (x, y))).unwrap(),
        };
        let mut live = saved.clone();
        live.push(binding);
        live
    };

    // 不同按键或前缀的完整命中不能抢走中键粘贴的偏斜尖角复核。
    let offset = [[0, 0], [10, 100], [100, 0]];
    for (mouse, held) in [
        (MouseButton::Right, vec![]),
        (MouseButton::Middle, vec![Button::Key(162)]),
    ] {
        v.triggers
            .replace_bindings(with_extra(copy, mouse, held, offset));
        v.set_practice_target(Some(paste), cx);
        draw_review_stroke(v, &offset, cx);
        assert_eq!(v.practice_matches(), [(paste, GESTURE_ACCEPT)]);
        check_round_feedback(v, "偏斜尖角");
        check_round(v, paste, 1, 1);
        v.set_practice_target(None, cx);
        assert_eq!(v.practice_matches(), [(extra, 1000)]);
    }

    // 在相同触发条件下，复制的完整画法仍优先于粘贴的纠偏。
    v.triggers
        .replace_bindings(with_extra(copy, MouseButton::Middle, vec![], offset));
    v.set_practice_target(Some(paste), cx);
    draw_review_stroke(v, &offset, cx);
    assert_eq!(v.practice_matches(), [(extra, 1000)]);
    check_round(v, paste, 0, 1);
    check_round_feedback(v, "未命中");

    // 右键同样发送 Ctrl+V，不能让中键本来无法识别的笔迹计为命中。
    let target = saved.iter().find(|b| b.spec.id == paste).unwrap();
    v.triggers.replace_bindings(with_extra(
        target,
        MouseButton::Right,
        vec![],
        PASTE_MISSES[0],
    ));
    v.set_practice_target(Some(paste), cx);
    draw_review_stroke(v, &PASTE_MISSES[0], cx);
    assert!(v.practice_matches().is_empty());
    check_round(v, paste, 0, 1);
    v.set_practice_target(None, cx);
    assert_eq!(v.practice_matches(), [(extra, 1000)]);
    v.triggers.replace_bindings(saved);
}
