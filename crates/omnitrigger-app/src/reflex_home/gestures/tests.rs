use super::*;
use serde_json::Value;

mod focused;

pub(super) fn draft(changes: Vec<Value>) -> Preview {
    let dir = tempfile::tempdir().unwrap();
    let request = Request {
        title: "试画手势".into(),
        base: None,
        changes,
    };
    reflex::stage(&dir.path().join("bindings.json"), request, false).unwrap()
}

#[test]
#[ignore = "独立隐藏窗口，只向试画区提交合成轨迹，不安装监听或执行动作"]
fn isolated_gesture_review() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("bindings.json");
    settings::use_path(path.clone()).unwrap();
    let paths: [&[[i32; 2]]; 3] = [
        &[[75, 0], [20, 0], [0, 30], [0, 70], [20, 100], [75, 100]],
        &[[0, 0], [50, 100], [100, 0]],
        &[[100, 50], [0, 50], [0, 0]],
    ];
    let changes = paths
        .iter()
        .zip([
            ("复制", vec![162, 67]),
            ("粘贴", vec![162, 86]),
            ("退格", vec![8]),
        ])
        .map(|(shape, (name, keys))| {
            json!({
                "held":[], "enabled":true,"message":name,
                "activation":{"kind":"gesture","value":{"button":{"kind":"middle"},"shape":shape}},
                "action":{"kind":"send_shortcut","keys":keys}
            })
        })
        .collect();
    let preview = reflex::stage(
        &path,
        Request {
            title: "手势试画".into(),
            base: None,
            changes,
        },
        true,
    )
    .unwrap();
    let pending = path.with_file_name("bindings.json.reflex-review");
    let record = std::fs::read(&pending).unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    Application::new()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::message_input::init(cx);
            let options = WindowOptions {
                show: false,
                focus: false,
                ..Default::default()
            };
            let handle = cx
                .open_window(options, |window, cx| {
                    let handle = gpui::Window::window_handle(&*window);
                    cx.new(|cx| {
                        Workspace::new(
                            cx,
                            StartupOptions {
                                mouse_shortcuts: None,
                                wheel_input_policy: WheelInputPolicy::Unfiltered,
                                ui_smoke: false,
                                browser_connector_settings: false,
                                appearance_settings: false,
                                text_history_page: false,
                                text_history_target: None,
                                text_history_ui_window: None,
                                panel: false,
                                wheel: None,
                                overlay_launch_target: None,
                                wheel_editor: false,
                                listen: false,
                                test_profile: Some("手势核对".into()),
                                test_data: true,
                            },
                            handle,
                            Err("使用系统标题栏".into()),
                        )
                    })
                })
                .unwrap();
            let (saved, initial_feedback) = handle
                .update(cx, |v, _, cx| {
                    assert!(!v.listen && v.backend.is_none() && v.home.trial.is_none());
                    assert_eq!(v.home.draft.as_ref().unwrap().ids, preview.ids);
                    v.gesture_draft.load(Some(right()));
                    v.toggle_practice(cx);
                    assert!(v.home.practice.is_some());
                    let pad = v.home.practice.as_ref().unwrap();
                    let feedback = v.feedback(pad, &[]);
                    assert!(feedback.reference.is_none());
                    (v.triggers.bindings().to_vec(), feedback.text)
                })
                .unwrap();
            let draw = |cx: &mut App| {
                AnyWindowHandle::from(handle)
                    .update(cx, |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear();
                    })
                    .unwrap();
            };
            draw(cx);
            // 摆放位置不影响形状。先验证移动、抬起、重画，再确认离页和刷新取消试画。
            for (route, id) in paths.into_iter().zip(&preview.ids) {
                handle
                    .update(cx, |v, _, cx| {
                        draw_review_stroke(v, route, cx);
                        let matches = v.practice_matches();
                        assert_eq!(matches, [(*id, 1000)]);
                        assert!(v.replacement_stroke().is_none());
                        let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
                        assert!(feedback.text.contains(&preview.after(*id).unwrap().message));
                        assert!(feedback.reference.is_none());
                        assert_eq!(v.gesture_draft.shape, Some(right()));
                        assert!(v.home.trial.is_none() && v.hits.is_empty());
                        assert_eq!(v.manual_run_count, 0);
                        assert_eq!(v.triggers.bindings(), saved);
                    })
                    .unwrap();
                draw(cx);
            }
            // 试画提示只解释这一笔，不生成命中、替换手势或改动待确认方案。
            let paste = shape(preview.after(preview.ids[1]).unwrap()).unwrap();
            let w = [[0, 0], [25, 100], [50, 50], [75, 100], [100, 0]];
            let round = [
                [0, 0],
                [3, 38],
                [10, 71],
                [22, 92],
                [35, 100],
                [48, 92],
                [60, 71],
                [67, 38],
                [70, 0],
            ];
            let reversed = [[100, 0], [50, 100], [0, 0]];
            for (route, reason) in [
                (&w[..], "折返"),
                (&round[..], "偏圆"),
                (&reversed[..], "反了"),
            ] {
                handle
                    .update(cx, |v, _, cx| {
                        draw_review_stroke(v, route, cx);
                        let matches = v.practice_matches();
                        assert!(matches.is_empty(), "{route:?} {matches:?}");
                        let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
                        assert!(
                            feedback.text.contains(reason),
                            "{route:?} {}",
                            feedback.text
                        );
                        assert_eq!(feedback.reference, Some(paste));
                        assert!(v.replacement_stroke().is_none());
                        assert_eq!(v.gesture_draft.shape, Some(right()));
                        assert_eq!(v.home.draft.as_ref().unwrap().next, preview.next);
                        assert_eq!(v.triggers.bindings(), saved);
                        assert_eq!(std::fs::read(&pending).unwrap(), record);
                    })
                    .unwrap();
                draw(cx);
            }
            let start_drift = [[0, 4], [0, 0], [8, 14], [16, 0]];
            handle
                .update(cx, |v, _, cx| {
                    v.review_gesture_input(PadInput::Start(point(px(30.), px(20.)), 1.), cx);
                    v.review_gesture_input(PadInput::Cancel, cx);
                    let pad = v.home.practice.as_ref().unwrap();
                    assert!(pad.pad.shape.is_none() && v.practice_matches().is_empty());
                    let feedback = v.feedback(pad, &[]);
                    assert_eq!(feedback.text, initial_feedback);
                    assert!(feedback.reference.is_none());
                    // 快速小 V 的尖点距前一采样各 2 px，最后一段只收到松手坐标。
                    draw_review_stroke(v, &[[0, 0], [5, 9], [6, 12], [8, 14], [16, 0]], cx);
                    let matches = v.practice_matches();
                    assert_eq!(matches.len(), 1);
                    assert_eq!(matches[0].0, preview.ids[1]);
                    assert!(!v.home.practice.as_ref().unwrap().pad.too_short());
                    // 预览与已保存列表都按物理坐标复核。此处 2 倍缩放，抬起偏移 4 px。
                    draw_short_v(v, cx);
                    let matches = v.practice_matches();
                    assert_eq!(matches.len(), 1);
                    assert_eq!(matches[0].0, preview.ids[1]);
                    let pad = v.home.practice.as_ref().unwrap();
                    let feedback = v.feedback(pad, &matches);
                    assert!(feedback.text.contains("已忽略松手偏移"));
                    assert!(feedback.reference.is_none());
                    assert!(v.replacement_stroke().is_none());
                    assert_eq!(std::fs::read(&pending).unwrap(), record);
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    draw_review_stroke(v, &start_drift, cx);
                    let matches = v.practice_matches();
                    assert_eq!(matches.len(), 1);
                    assert_eq!(matches[0].0, preview.ids[1]);
                    let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
                    assert!(feedback.text.contains("已忽略起笔偏移"));
                    assert!(feedback.reference.is_none());
                    assert!(v.replacement_stroke().is_none());
                    assert_eq!(std::fs::read(&pending).unwrap(), record);

                    // 选择练习目标前的自由试画不计入本轮。纠偏命中算一笔。
                    let paste_id = preview.ids[1];
                    // 同样的两次漏判在预览中只能练习，不能向待确认方案追加画法。
                    draw_paste_misses(v, paste_id, cx);
                    assert!(v.practice_suggestion().is_none());
                    assert_eq!(std::fs::read(&pending).unwrap(), record);
                    v.set_practice_target(Some(paste_id), cx);
                    check_round(v, paste_id, 0, 0);
                    draw_short_v(v, cx);
                    check_round(v, paste_id, 1, 1);
                    check_round_feedback(v, "命中");
                    assert!(v.replacement_stroke().is_none());
                })
                .unwrap();
            draw(cx);
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    let paste_id = preview.ids[1];
                    let copy_id = preview.ids[0];
                    // 重绘、重复抬起和中途离开画板都不能增加分母。
                    check_round(v, paste_id, 1, 1);
                    let start = PadInput::Start(point(px(0.), px(0.)), 1.);
                    let release = PadInput::End(Some((point(px(0.), px(0.)), 1.)));
                    v.review_gesture_input(release, cx);
                    v.review_gesture_input(start, cx);
                    v.review_gesture_input(PadInput::Cancel, cx);
                    v.review_gesture_input(release, cx);
                    check_round(v, paste_id, 1, 1);

                    draw_review_stroke(v, paths[0], cx);
                    check_round(v, paste_id, 1, 2);
                    check_round_feedback(v, "未命中");
                    draw_review_stroke(v, &w, cx);
                    check_round(v, paste_id, 1, 3);
                    check_round_feedback(v, "未命中");
                    v.review_gesture_input(start, cx);
                    v.review_gesture_input(release, cx);
                    check_round(v, paste_id, 1, 4);
                    check_round_feedback(v, "太短");

                    v.set_practice_target(Some(paste_id), cx);
                    check_round(v, paste_id, 0, 0);
                    draw_review_stroke(v, paths[1], cx);
                    check_round(v, paste_id, 1, 1);
                    v.set_practice_target(Some(copy_id), cx);
                    check_round(v, copy_id, 0, 0);
                    draw_review_stroke(v, paths[0], cx);
                    check_round(v, copy_id, 1, 1);
                    v.set_practice_target(None, cx);
                    assert!(v.home.practice.as_ref().unwrap().round.is_none());
                    assert_eq!(std::fs::read(&pending).unwrap(), record);
                    assert_eq!(v.triggers.bindings(), saved);
                    assert!(v.home.trial.is_none() && v.hits.is_empty());
                    assert_eq!(v.manual_run_count, 0);

                    v.toggle_practice(cx);
                    assert!(v.home.practice.is_none());
                    v.toggle_practice(cx);
                    v.review_gesture_input(start, cx);
                    v.review_gesture_input(release, cx);
                    let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &[]);
                    assert!(feedback.text.contains("太短"));
                    assert!(feedback.reference.is_none());
                    v.set_practice_target(Some(paste_id), cx);
                    v.review_gesture_input(start, cx);
                    v.reload_home(cx);
                    v.review_gesture_input(release, cx);
                    assert!(v.home.practice.is_none());
                    v.toggle_practice(cx);
                    assert!(v.home.practice.as_ref().unwrap().round.is_none());
                    v.set_practice_target(Some(copy_id), cx);
                    draw_review_stroke(v, paths[0], cx);
                    check_round(v, copy_id, 1, 1);
                    v.open_page(Page::Actions, cx);
                    assert!(v.home.practice.is_none());
                    assert_eq!(v.triggers.bindings(), saved);
                    assert_eq!(std::fs::read(&pending).unwrap(), record);
                    assert_eq!(
                        reflex::pending(&path, false).unwrap().unwrap().next,
                        preview.next
                    );
                    // 只在隔离窗口内换入已保存手势的内存样本，不确认、写回或执行。
                    v.page = Page::Home;
                    v.home.draft = None;
                    v.triggers.replace_bindings(preview.next.clone());
                    v.toggle_practice(cx);
                    v.review_gesture_input(start, cx);
                    v.review_gesture_input(PadInput::Move(point(px(50.), px(100.)), 1.), cx);
                    v.review_gesture_input(PadInput::End(Some((point(px(100.), px(0.)), 1.))), cx);
                    assert_eq!(v.practice_matches(), [(preview.ids[1], 1000)]);
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    v.triggers.replace_bindings(saved.clone());
                    assert!(v.practice_matches().is_empty());
                    v.toggle_practice(cx);
                    assert!(v.home.practice.is_none() && v.home.trial.is_none());
                    assert!(v.hits.is_empty() && v.backend.is_none());
                    assert_eq!(v.manual_run_count, 0);
                    assert_eq!(std::fs::read(&pending).unwrap(), record);

                    // 从这里开始只在临时配置中保存夹具，验证试画替换的完整核对流程。
                    preview.commit(&path, &saved).unwrap();
                    v.triggers.replace_bindings(preview.next.clone());
                    v.home
                        .input
                        .update(cx, |i, cx| i.set_text("未提交的需求", cx));
                    recent::tests::prepare(v, preview.ids[1], cx);
                    assert!(!pending.exists());
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    recent::tests::open(v, cx);
                    assert!(v.reviewing_gesture_miss());
                    assert!(v.practice_matches().is_empty());
                    check_round_feedback(v, "收笔多了回钩");
                    let drawn = v.replacement_stroke().unwrap();
                    let other = preview.ids[0];
                    assert!(!v.practice_includes(other));
                    v.stage_stroke(other, drawn, cx);
                    v.set_practice_target(Some(other), cx);
                    assert!(v.reviewing_gesture_miss() && !pending.exists());
                    assert!(v.hits.is_empty() && v.manual_run_count == 0);
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    let paste_id = preview.ids[1];
                    v.set_practice_target(Some(paste_id), cx);
                    check_round(v, paste_id, 0, 0);
                    v.toggle_practice(cx);
                    recent::tests::load_for_addition(v, paste_id, cx);
                    let missed = v.replacement_stroke().unwrap();
                    v.keep_stroke(missed, false, cx);
                    assert!(v.home.practice.as_ref().unwrap().keep_original);
                    assert!(!pending.exists());
                    v.stage_stroke(paste_id, missed, cx);
                    let draft = v.home.draft.as_ref().unwrap();
                    check_added_stroke(&preview, draft, paste_id, missed);
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                    assert_eq!(v.home.input.read(cx).text_ref(), "未提交的需求");
                    reflex::discard(&path, Some(draft)).unwrap();
                    v.reload_home(cx);
                    v.toggle_practice(cx);
                    draw_review_stroke(v, &w, cx);
                    let matches = v.practice_matches();
                    assert!(matches.is_empty());
                    let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
                    assert!(feedback.text.contains("折返"));
                    assert_eq!(feedback.reference, Some(paste));
                    let points = w.map(|[x, y]| (x, y));
                    let stroke = GestureShape::from_polyline(&points).unwrap();
                    assert_eq!(v.replacement_stroke(), Some(stroke));
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                    assert!(!pending.exists());
                    draw_short_v(v, cx);
                    let full =
                        GestureShape::from_polyline(&[(0, 0), (8, 14), (16, 0), (16, 4)]).unwrap();
                    check_saved_paste_correction(v, &preview, full, "已忽略松手偏移");
                    draw_review_stroke(v, &start_drift, cx);
                    let points = start_drift.map(|[x, y]| (x, y));
                    let full = GestureShape::from_polyline(&points).unwrap();
                    check_saved_paste_correction(v, &preview, full, "已忽略起笔偏移");
                    let split = [[0, 3], [0, 2], [0, 1], [0, 0], [8, 14], [16, 0]];
                    draw_review_stroke(v, &split, cx);
                    let full =
                        GestureShape::from_polyline(&[(0, 3), (0, 0), (8, 14), (16, 0)]).unwrap();
                    check_saved_paste_correction(v, &preview, full, "已忽略起笔偏移");
                    for route in [
                        &[[0, 5], [0, 0], [12, 23], [24, 0]][..],
                        &[[0, 6], [0, 3], [0, 0], [15, 27], [30, 0]],
                    ] {
                        draw_review_stroke(v, route, cx);
                        let points: Vec<_> = route.iter().map(|&[x, y]| (x, y)).collect();
                        let full = GestureShape::from_polyline(&points).unwrap();
                        check_saved_paste_correction(v, &preview, full, "已忽略起笔偏移");
                    }
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                    assert!(!pending.exists());
                    let start = PadInput::Start(point(px(0.), px(0.)), 1.);
                    let end = PadInput::End(Some((point(px(100.), px(0.)), 1.)));
                    v.review_gesture_input(start, cx);
                    assert!(v.home.practice.as_ref().unwrap().pad.corrections.is_empty());
                    assert!(v.replacement_stroke().is_none());
                    v.review_gesture_input(PadInput::Move(point(px(50.), px(100.)), 1.), cx);
                    v.review_gesture_input(end, cx);
                    let stroke = v.replacement_stroke().unwrap();
                    v.stage_stroke(preview.ids[0], stroke, cx);
                    let conflict = v.home.practice.as_ref().unwrap().issue.as_deref().unwrap();
                    assert!(conflict.contains("复制") && conflict.contains("粘贴"));
                    assert_eq!(v.replacement_stroke(), Some(stroke));
                    assert!(v.home.draft.is_none() && !pending.exists());
                    v.keep_stroke(stroke, true, cx);
                    v.stage_stroke(preview.ids[0], stroke, cx);
                    let conflict = v.home.practice.as_ref().unwrap().issue.as_deref().unwrap();
                    assert!(conflict.contains("这笔新画法") && conflict.contains("粘贴"));
                    assert!(v.home.draft.is_none() && !pending.exists());
                    v.keep_stroke(stroke, false, cx);
                    v.review_gesture_input(start, cx);
                    v.review_gesture_input(end, cx);
                    assert!(v.practice_matches().is_empty());
                    assert!(v.home.practice.as_ref().unwrap().issue.is_none());
                    v.stage_stroke(preview.ids[0], stroke, cx);
                    assert!(v.home.draft.is_none());
                    assert_eq!(v.replacement_stroke(), Some(right()));
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    let id = preview.ids[0];
                    v.stage_stroke(id, right(), cx);
                    assert!(v.home.practice.is_none() && pending.exists());
                    let proposed = v.home.draft.as_ref().unwrap();
                    assert_eq!(proposed.ids, [id]);
                    assert_eq!(shape(proposed.after(id).unwrap()), Some(right()));
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                })
                .unwrap();
            draw(cx);
            let suggestion = handle
                .update(cx, |v, _, cx| {
                    v.confirm_home(cx).unwrap();
                    assert_eq!(shape(v.binding(preview.ids[0]).unwrap()), Some(right()));
                    assert_eq!(v.home.input.read(cx).text_ref(), "未提交的需求");
                    assert!(v.home.has_undo && !pending.exists());
                    v.home.draft = reflex::pending(&path, true).unwrap();
                    v.confirm_home(cx).unwrap();
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert_eq!(v.home.input.read(cx).text_ref(), "未提交的需求");
                    v.toggle_practice(cx);
                    let paste_id = preview.ids[1];
                    check_short_turns(v, paste_id, preview.ids[2], cx);
                    check_tilted_corner(v, preview.ids[2], cx);
                    focused::check(v, paste_id, cx);
                    check_middle_strokes(v, paste_id, cx);
                    // 尖点稍偏的 V 应直接计为命中，重复练习也不建议新增画法。
                    v.set_practice_target(Some(paste_id), cx);
                    for x in [10, 90] {
                        for y in [0, 10] {
                            draw_review_stroke(v, &[[0, 0], [x, 100], [100, y]], cx);
                            let matches = v.practice_matches();
                            assert_eq!(matches.len(), 1);
                            assert_eq!(matches[0].0, paste_id);
                            let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
                            assert!(feedback.text.contains("偏斜尖角"));
                            assert!(!feedback.text.contains('%'));
                            assert!(v.practice_suggestion().is_none());
                        }
                    }
                    check_round(v, paste_id, 4, 4);
                    for route in [
                        [[0, 0], [56, 60], [80, 21]],
                        [[0, 24], [24, 60], [80, 0]],
                        [[0, 30], [15, 100], [100, 0]],
                    ] {
                        draw_review_stroke(v, &route, cx);
                        assert_eq!(v.practice_matches(), [(paste_id, GESTURE_ACCEPT)]);
                        check_round_feedback(v, "两边不等长的尖角");
                        assert!(v.practice_suggestion().is_none());
                    }
                    check_round(v, paste_id, 7, 7);
                    for _ in 0..2 {
                        draw_review_stroke(
                            v,
                            &[[0, 0], [40, 80], [26, 80], [50, 100], [100, 0]],
                            cx,
                        );
                        assert!(v.practice_matches().is_empty());
                        check_round_feedback(v, "多了折返");
                        assert!(v.practice_suggestion().is_none());
                    }
                    check_round(v, paste_id, 7, 9);
                    draw_review_stroke(v, &[[0, 0], [8, 16], [5, 16], [10, 20], [20, 0]], cx);
                    check_round_feedback(v, "已忽略中途轻微抖动");
                    check_round(v, paste_id, 8, 10);
                    check_paste_hook(v, paste_id, cx);
                    check_round_tip_with_paste_alias(v, &preview, cx);
                    let back = preview.ids[2];
                    v.set_practice_target(Some(back), cx);
                    for height in [24, 32] {
                        draw_review_stroke(v, &[[12, height], [0, height], [0, 0]], cx);
                        assert_eq!(v.practice_matches(), [(back, GESTURE_ACCEPT)]);
                        check_round_feedback(v, "较短的第一段");
                        assert!(v.practice_suggestion().is_none());
                    }
                    check_round(v, back, 2, 2);
                    for route in [
                        &[[120, 20], [0, 20], [0, 0]][..],
                        &[[120, 11], [0, 16], [0, 0]],
                        &[[120, 16], [8, 16], [4, 15], [1, 12], [0, 8], [0, 0]],
                    ] {
                        draw_review_stroke(v, route, cx);
                        assert_eq!(v.practice_matches(), [(back, GESTURE_ACCEPT)]);
                        check_round_feedback(v, "较短的第二段");
                    }
                    check_round(v, back, 5, 5);
                    let corner = [[24, 12], [12, 14], [10, 10], [0, 12], [0, 0]];
                    let dense = [[24, 12], [12, 14], [12, 13], [10, 10], [0, 12], [0, 0]];
                    for points in [&corner[..], &dense[..]] {
                        draw_review_stroke(v, points, cx);
                        let matches = v.practice_matches();
                        assert_eq!(matches.len(), 1);
                        assert_eq!(matches[0].0, back);
                        check_round_feedback(v, "已忽略直角手势的轻微抖动");
                        assert!(v.practice_suggestion().is_none());
                    }
                    check_round(v, back, 7, 7);
                    v.set_practice_target(None, cx);
                    let raw = GestureShape::from_polyline(&corner.map(|[x, y]| (x, y))).unwrap();
                    assert_eq!(v.replacement_stroke(), Some(raw));
                    check_backspace_release(v, back, cx);
                    check_corner_release(v, back, &corner, cx);
                    let copy = preview.ids[0];
                    v.set_practice_target(Some(copy), cx);
                    for route in [
                        [[13, 0], [0, 9], [5, 20], [25, 25]],
                        [[90, 0], [15, 20], [0, 65], [40, 100]],
                    ] {
                        draw_review_stroke(v, &route, cx);
                        let matches = v.practice_matches();
                        assert_eq!(matches.len(), 1);
                        assert_eq!(matches[0].0, copy);
                        check_round_feedback(v, "已对齐弧线两端");
                        assert!(v.practice_suggestion().is_none());
                    }
                    check_round(v, copy, 2, 2);
                    draw_review_stroke(
                        v,
                        &[
                            [98, 40],
                            [87, 17],
                            [66, 2],
                            [40, 0],
                            [17, 11],
                            [2, 32],
                            [0, 58],
                            [11, 81],
                            [32, 96],
                            [58, 98],
                            [81, 87],
                        ],
                        cx,
                    );
                    assert_eq!(v.practice_matches(), [(copy, GESTURE_ACCEPT)]);
                    check_round_feedback(v, "倾斜的弧线开口");
                    check_round(v, copy, 3, 3);
                    draw_review_stroke(
                        v,
                        &[
                            [75, 0],
                            [20, 0],
                            [0, 30],
                            [0, 50],
                            [0, 30],
                            [0, 70],
                            [20, 100],
                            [75, 100],
                        ],
                        cx,
                    );
                    assert!(v.practice_matches().is_empty());
                    check_round_feedback(v, "多了折返");
                    check_round(v, copy, 3, 4);
                    // 连续手抖由核心复核，两次都应命中，保留原笔供手工编辑。
                    let noisy = [
                        [6, -8],
                        [3, -9],
                        [1, -9],
                        [-1, -6],
                        [-5, -8],
                        [-5, -8],
                        [-9, -5],
                        [-4, 1],
                        [-6, 1],
                        [-8, 1],
                        [-6, 6],
                        [-4, 9],
                        [-3, 11],
                        [-1, 12],
                        [5, 8],
                        [7, 12],
                        [6, 11],
                    ];
                    for _ in 0..2 {
                        draw_review_stroke(v, &noisy, cx);
                        assert_eq!(v.practice_matches(), [(copy, GESTURE_ACCEPT)]);
                        check_round_feedback(v, "已减轻连续抖动的影响");
                        assert!(v.practice_suggestion().is_none());
                    }
                    check_round(v, copy, 5, 6);
                    let pad = &v.home.practice.as_ref().unwrap().pad;
                    let [GestureCorrection::Smoothed(filtered)] = pad.corrections.as_slice() else {
                        panic!("试画未保留降噪结果");
                    };
                    let raw = pad.shape.unwrap();
                    assert_ne!(raw, *filtered);
                    v.set_practice_target(None, cx);
                    assert_eq!(v.replacement_stroke(), Some(raw));
                    assert!(v.practice_suggestion().is_none());
                    assert!(v.home.draft.is_none() && !pending.exists());
                    check_compact_practice(v, copy, cx);
                    check_dense_copy(v, copy, cx);
                    for next in [paste_id, preview.ids[0]] {
                        draw_paste_misses(v, paste_id, cx);
                        let stale = v.practice_suggestion().unwrap();
                        v.set_practice_target(Some(next), cx);
                        check_round(v, next, 0, 0);
                        assert!(v.practice_suggestion().is_none());
                        v.stage_practice_suggestion(stale, cx);
                        assert!(v.home.draft.is_none() && !pending.exists());
                    }

                    draw_paste_misses(v, paste_id, cx);
                    let candidate = v.practice_suggestion().unwrap();
                    assert_eq!(candidate.id, paste_id);
                    assert_eq!(
                        (candidate.before, candidate.after, candidate.total),
                        (0, 2, 2)
                    );
                    draw_review_stroke(v, paths[1], cx);
                    let retained = v.practice_suggestion().unwrap();
                    assert_eq!(retained.id, paste_id);
                    assert_eq!(retained.drawn, candidate.drawn);
                    assert_eq!((retained.before, retained.after, retained.total), (1, 3, 3));
                    check_round(v, paste_id, 1, 3);
                    assert!(!pending.exists());
                    retained
                })
                .unwrap();
            draw(cx);
            let added = handle
                .update(cx, |v, _, cx| {
                    // 回放不改真实成绩。只有点核对后才生成方案，原配置仍保持不变。
                    assert_eq!(v.practice_suggestion(), Some(suggestion));
                    check_round(v, suggestion.id, 1, 3);
                    v.stage_practice_suggestion(suggestion, cx);
                    assert!(v.home.practice.is_none() && pending.exists());
                    let draft = v.home.draft.as_ref().unwrap();
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                    check_added_stroke(&preview, draft, suggestion.id, suggestion.drawn)
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    v.confirm_home(cx).unwrap();
                    assert_eq!(shape(v.binding(added).unwrap()), Some(suggestion.drawn));
                    v.toggle_practice(cx);
                    let mut exact = false;
                    for route in &PASTE_MISSES {
                        draw_review_stroke(v, route, cx);
                        let matches = v.practice_matches();
                        assert_eq!(matches.len(), 1);
                        assert_eq!(matches[0].0, added);
                        exact |= matches[0].1 == 1000;
                    }
                    assert!(exact, "至少一笔应与新增画法完全相同");
                    draw_review_stroke(v, paths[1], cx);
                    assert_eq!(v.practice_matches(), [(suggestion.id, 1000)]);
                    v.toggle_practice(cx);
                    v.home.draft = reflex::pending(&path, true).unwrap();
                    assert_eq!(v.home.draft.as_ref().unwrap().ids, [added]);
                    v.confirm_home(cx).unwrap();
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                    assert_eq!(v.home.input.read(cx).text_ref(), "未提交的需求");
                    assert!(v.hits.is_empty() && !pending.exists());
                    assert_eq!(v.manual_run_count, 0);
                    // 给横段为竖段两倍的退格新增等长画法，原绑定必须保留。
                    v.toggle_practice(cx);
                    draw_corner(v, 100., cx);
                    let stroke = v.replacement_stroke().unwrap();
                    v.keep_stroke(stroke, true, cx);
                    assert!(v.home.practice.as_ref().unwrap().keep_original);
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    let source = preview.ids[2];
                    let stroke = v.replacement_stroke().unwrap();
                    v.stage_stroke(source, stroke, cx);
                    let draft = v.home.draft.as_ref().unwrap();
                    assert_eq!(draft.ids.len(), 1);
                    let added = draft.after(draft.ids[0]).unwrap();
                    assert_ne!(added.spec.id, source);
                    assert_eq!(draft.after(source), preview.after(source));
                    assert_eq!(shape(added), Some(stroke));
                    assert!(retained_strokes(draft, added).is_some());
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert_eq!(settings::load_from(&path).unwrap(), preview.next);
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    let added = v.home.draft.as_ref().unwrap().ids[0];
                    v.confirm_home(cx).unwrap();
                    v.toggle_practice(cx);
                    assert!(!v.home.practice.as_ref().unwrap().keep_original);
                    let saved_bytes = std::fs::read(&path).unwrap();
                    let back = preview.ids[2];
                    v.set_practice_target(Some(back), cx);
                    check_round(v, back, 0, 0);
                    for (width, id, count) in [(100., added, 1), (200., back, 2)] {
                        draw_corner(v, width, cx);
                        assert_eq!(v.practice_matches(), [(id, 1000)]);
                        check_round(v, back, count, count);
                        check_round_feedback(v, "命中");
                    }
                    // 同一个退格操作的两种画法同时入围，也只能增加一次命中。
                    draw_corner(v, 140., cx);
                    let matches = v.practice_matches();
                    assert_eq!(matches.len(), 2);
                    let keys = matches
                        .iter()
                        .map(|&(id, _)| v.binding(id).map(|b| &b.action));
                    assert_eq!(
                        crate::gesture_choice::shared_shortcut(keys).unwrap().keys,
                        [8]
                    );
                    check_round(v, back, 3, 3);
                    check_round_feedback(v, "命中");
                    assert!(v.replacement_stroke().is_none());
                    let full = v.home.practice.as_ref().unwrap().pad.shape.unwrap();
                    v.set_practice_target(None, cx);
                    assert!(v.home.practice.as_ref().unwrap().round.is_none());
                    assert_eq!(v.replacement_stroke(), Some(full));

                    // 仅在内存修改另一条退格的发送时序，仍然同名，但需要选择。
                    let live = v.triggers.bindings().to_vec();
                    let mut changed = live.clone();
                    let other = changed.iter_mut().find(|b| b.spec.id == added).unwrap();
                    let ActionSpec::SendShortcut(shortcut) = &mut other.action else {
                        panic!("退格夹具应发送快捷键");
                    };
                    shortcut.timing.key_down_delay_ms = 10;
                    v.triggers.replace_bindings(changed);
                    v.set_practice_target(Some(back), cx);
                    check_round(v, back, 0, 0);
                    draw_corner(v, 140., cx);
                    check_round(v, back, 0, 1);
                    check_round_feedback(v, "需选择");
                    v.triggers.replace_bindings(live);
                    assert_eq!(std::fs::read(&path).unwrap(), saved_bytes);
                    assert!(!pending.exists() && v.hits.is_empty());
                    assert_eq!(v.manual_run_count, 0);
                    v.toggle_practice(cx);
                    v.home.draft = reflex::pending(&path, true).unwrap();
                    v.confirm_home(cx).unwrap();
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert_eq!(v.home.input.read(cx).text_ref(), "未提交的需求");
                    // 保留这批手势，使用同一窗口核对仅提示的出厂组合。
                    assert!(v.notice_entry(cx).is_some());
                    v.open_notices(cx);
                    assert!(v.home_changes_pending() && !v.home_idle());
                    v.toggle_practice(cx);
                    assert!(v.home.practice.is_none() && !pending.exists());
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    v.stage_notices(cx);
                    assert!(v.home.notice_review.is_none());
                    let proposed = v.home.draft.as_ref().unwrap();
                    assert_eq!(proposed.ids, [1, 2, 3]);
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert!(v.notice_entry(cx).is_none());
                })
                .unwrap();
            draw(cx);
            handle
                .update(cx, |v, _, cx| {
                    v.confirm_home(cx).unwrap();
                    assert!(v.notice_entry(cx).is_none());
                    assert!(preview
                        .ids
                        .iter()
                        .all(|&id| v.binding(id) == preview.after(id)));
                    assert_eq!(v.home.input.read(cx).text_ref(), "未提交的需求");
                    v.home.draft = reflex::pending(&path, true).unwrap();
                    v.confirm_home(cx).unwrap();
                    assert_eq!(v.triggers.bindings(), preview.next);
                    assert!(v.hits.is_empty() && v.backend.is_none());
                    assert_eq!(v.manual_run_count, 0);
                    send.send(()).unwrap();
                })
                .unwrap();
            cx.quit();
        });
    recv.recv().unwrap();
}

const PASTE_MISSES: [[[i32; 2]; 3]; 2] =
    [[[0, 0], [4, 100], [100, 0]], [[0, 0], [4, 100], [100, 5]]];

pub(super) const SMALL_U: [[i32; 2]; 7] =
    [[0, 0], [1, 8], [4, 14], [8, 17], [12, 14], [15, 8], [16, 0]];

fn check_round_tip_with_paste_alias(
    v: &mut Workspace,
    preview: &Preview,
    cx: &mut Context<Workspace>,
) {
    // 标准 V 明确判为偏圆，另一种偏斜 V 的相似度却落在可推荐区间。
    let paste = preview.ids[1];
    let mut alias = preview.after(paste).unwrap().clone();
    alias.spec.id = 1000;
    let Activation::Gesture { shape, .. } = &mut alias.spec.activation else {
        panic!("夹具应为手势");
    };
    *shape = GestureShape::from_polyline(&[(0, 0), (10, 100), (100, 0)]).unwrap();
    let mut live = preview.next.clone();
    live.push(alias);
    v.triggers.replace_bindings(live);
    v.set_practice_target(Some(paste), cx);
    for _ in 0..2 {
        draw_review_stroke(v, &SMALL_U, cx);
        assert!(v.practice_matches().is_empty());
        check_round_feedback(v, "转角偏圆");
        assert!(v.practice_suggestion().is_none());
    }
    check_round(v, paste, 0, 2);
    v.triggers.replace_bindings(preview.next.clone());
}

pub(super) const SMALL_C: [[i32; 2]; 8] = [
    [10, 4],
    [7, 0],
    [3, 0],
    [0, 4],
    [0, 9],
    [4, 13],
    [9, 13],
    [12, 12],
];

fn check_compact_practice(v: &mut Workspace, copy: u64, cx: &mut Context<Workspace>) {
    v.set_practice_target(Some(copy), cx);
    // 两笔归一化后都接近目标，但实际没有起笔，不能靠新增画法解决。
    for x in [17, 16] {
        draw_review_stroke(v, &[[10, 4], [7, 0], [0, 0], [0, 9], [8, 13], [x, 13]], cx);
        assert!(v.practice_matches().is_empty());
        check_round_feedback(v, "未命中 · 请画大一点");
        assert!(v.practice_suggestion().is_none());
    }
    check_round(v, copy, 0, 2);
    // 轨迹已足长，外包框仅有 11 × 11。只比较形状会误报命中。
    let small = [[10, 3], [7, 0], [0, 0], [0, 9], [3, 11], [8, 11], [11, 9]];
    draw_review_stroke(v, &small, cx);
    let pad = &v.home.practice.as_ref().unwrap().pad;
    assert_eq!(pad.start, StrokeStart::TooSmall);
    assert!(
        shape(v.binding(copy).unwrap())
            .unwrap()
            .match_score(&pad.shape.unwrap())
            >= GESTURE_ACCEPT
    );
    assert!(v.practice_matches().is_empty());
    check_round_feedback(v, "请画大一点");
    check_round(v, copy, 0, 3);
    draw_review_stroke(v, &SMALL_C, cx);
    assert_eq!(
        v.home.practice.as_ref().unwrap().pad.start,
        StrokeStart::CompactArc
    );
    check_round_feedback(v, "命中");
    check_round(v, copy, 1, 4);
    draw_review_stroke(v, &small.map(|[x, y]| [x * 3, y * 3]), cx);
    assert_eq!(
        v.home.practice.as_ref().unwrap().pad.start,
        StrokeStart::Normal
    );
    check_round_feedback(v, "命中");
    check_round(v, copy, 2, 5);
    v.set_practice_target(None, cx);
    draw_review_stroke(v, &small, cx);
    check_round_feedback(v, "请画大一点");
    assert!(v.replacement_stroke().is_some());
}

fn check_dense_copy(v: &mut Workspace, copy: u64, cx: &mut Context<Workspace>) {
    let points = [
        [10, 3],
        [9, 1],
        [7, 0],
        [5, 0],
        [4, 0],
        [2, 1],
        [1, 3],
        [0, 5],
        [0, 7],
        [0, 9],
        [1, 11],
        [2, 13],
        [4, 14],
        [5, 14],
        [7, 14],
        [9, 13],
        [10, 11],
    ];
    let (&[end_x, end_y], short) = points.split_last().unwrap();
    let [x, y] = points[0];
    let mut trace = omnitrigger_core::GestureTrace::new((x, y));
    for &[x, y] in &short[1..] {
        trace.push((x, y));
    }
    // 两笔都已起步，只有松手时补上最后一段才从约 30.1 px 达到 32.4 px。
    assert!(trace.started());
    v.set_practice_target(Some(copy), cx);
    draw_review_stroke(v, short, cx);
    assert!(v.practice_matches().is_empty());
    check_round_feedback(v, "太短");
    check_round(v, copy, 0, 1);

    trace.push((end_x, end_y));
    let full = trace.shape().unwrap();
    draw_review_stroke(v, &points, cx);
    let practice = v.home.practice.as_ref().unwrap();
    assert_eq!(practice.pad.start, StrokeStart::Normal);
    assert_eq!(practice.pad.shape, Some(full));
    let matches = v.practice_matches();
    assert_eq!(matches.len(), 1);
    let template = shape(v.binding(copy).unwrap()).unwrap();
    assert_eq!(
        matches[0],
        (copy, practice.pad.ending.score(&template, &full))
    );
    assert!(!v.feedback(practice, &matches).text.contains("（已"));
    check_round_feedback(v, "命中");
    check_round(v, copy, 1, 2);
    assert!(v.practice_suggestion().is_none());
    v.set_practice_target(None, cx);
    assert_eq!(v.replacement_stroke(), Some(full));

    // 中键练习用原始包，开口恰好达到半高、或者一端偏移一个像素时也应命中。
    v.set_practice_target(Some(copy), cx);
    for (i, point) in [(16, [10, 10]), (0, [9, 3]), (16, [9, 11])] {
        let mut route = points;
        route[i] = point;
        let [x, y] = route[0];
        let mut raw = omnitrigger_core::GestureTrace::new((x, y));
        for &[x, y] in &route[1..] {
            raw.push((x, y));
        }
        v.apply_middle_stroke(Instant::now(), raw, false);
        check_round_feedback(v, "命中");
    }
    check_round(v, copy, 3, 3);
    v.set_practice_target(None, cx);
}

fn draw_paste_misses(v: &mut Workspace, target: u64, cx: &mut Context<Workspace>) {
    v.set_practice_target(Some(target), cx);
    for (index, route) in PASTE_MISSES.iter().enumerate() {
        assert!(v.practice_suggestion().is_none());
        draw_review_stroke(v, route, cx);
        assert!(v.practice_matches().is_empty());
        check_round(v, target, 0, index as u32 + 1);
    }
}

fn check_added_stroke(saved: &Preview, draft: &Preview, source: u64, drawn: GestureShape) -> u64 {
    assert_eq!(draft.ids.len(), 1);
    let added = draft.ids[0];
    assert!(saved.after(added).is_none());
    let mut expected = saved.next.clone();
    let mut alias = saved.after(source).unwrap().clone();
    alias.spec.id = added;
    let Activation::Gesture { shape, .. } = &mut alias.spec.activation else {
        panic!("源操作应为手势");
    };
    *shape = drawn;
    expected.push(alias);
    assert_eq!(draft.next, expected);
    added
}

fn check_round(v: &Workspace, target: u64, hits: u32, total: u32) {
    let practice = v.home.practice.as_ref().unwrap();
    let round = practice.round.as_ref().unwrap();
    assert_eq!(round.target.spec.id, target);
    assert_eq!((round.hits, round.total), (hits, total));
    if total == 0 {
        assert!(practice.pad.shape.is_none() && practice.pad.corrections.is_empty());
        assert!(v.practice_matches().is_empty());
    }
}

fn check_round_feedback(v: &Workspace, expected: &str) {
    let matches = v.practice_matches();
    let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
    assert!(feedback.text.contains(expected), "{}", feedback.text);
    if expected == "命中" {
        assert!(!feedback.text.contains("未命中"), "{}", feedback.text);
    }
}

fn draw_review_stroke(v: &mut Workspace, route: &[[i32; 2]], cx: &mut Context<Workspace>) {
    let at = |[x, y]: [i32; 2]| point(px((x + 30) as f32), px((y + 20) as f32));
    v.review_gesture_input(PadInput::Start(at(route[0]), 1.), cx);
    assert!(v.practice_matches().is_empty());
    // 快速划动的末点可能只有松手事件携带。
    let (&end, moves) = route[1..].split_last().unwrap();
    for &p in moves {
        v.review_gesture_input(PadInput::Move(at(p), 1.), cx);
    }
    v.review_gesture_input(PadInput::End(Some((at(end), 1.))), cx);
}

fn check_short_turns(v: &mut Workspace, paste: u64, back: u64, cx: &mut Context<Workspace>) {
    for (target, route) in [
        (paste, [[0, 0], [6, 13], [8, 14], [10, 12], [16, 0]]),
        (back, [[22, 11], [2, 10], [0, 10], [0, 9], [0, 0]]),
    ] {
        v.set_practice_target(Some(target), cx);
        draw_review_stroke(v, &route, cx);
        let matches = v.practice_matches();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, target);
        check_round_feedback(v, "命中");
        check_round(v, target, 1, 1);
    }
    v.set_practice_target(None, cx);
}

fn check_tilted_corner(v: &mut Workspace, back: u64, cx: &mut Context<Workspace>) {
    v.set_practice_target(Some(back), cx);
    for route in [
        [[107, 15], [10, 39], [0, 0]],
        [[40, 51], [0, 40], [11, 0]],
        [[110, 9], [10, 39], [0, 0]],
        [[98, 11], [13, 39], [0, 0]],
    ] {
        draw_review_stroke(v, &route, cx);
        assert_eq!(v.practice_matches(), [(back, GESTURE_ACCEPT)]);
        check_round_feedback(v, "已识别倾斜的直角");
        assert!(v.practice_suggestion().is_none());
    }
    check_round(v, back, 4, 4);
    v.set_practice_target(None, cx);
    let route = [[109, 8], [12, 39], [0, 0]];
    draw_review_stroke(v, &route, cx);
    let full = GestureShape::from_polyline(&route.map(|[x, y]| (x, y))).unwrap();
    assert_eq!(v.practice_matches(), [(back, GESTURE_ACCEPT)]);
    assert_eq!(v.replacement_stroke(), Some(full));
}

fn check_middle_strokes(v: &mut Workspace, paste: u64, cx: &mut Context<Workspace>) {
    let trace = |points: &[(i32, i32)]| {
        let mut trace = omnitrigger_core::GestureTrace::new(points[0]);
        for &p in &points[1..] {
            trace.push(p);
        }
        trace
    };
    let good = || trace(&[(0, 0), (10, 20), (20, 0)]);
    v.set_practice_target(Some(paste), cx);
    // 隐藏窗口没有监听和登记，外部传来的旧回调无效。
    v.finish_middle_practice(0, Instant::now(), good(), false);
    check_round(v, paste, 0, 0);
    v.apply_middle_stroke(Instant::now(), good(), false);
    check_round(v, paste, 1, 1);
    check_round_feedback(v, "命中");
    v.apply_middle_stroke(Instant::now(), good(), true);
    check_round_feedback(v, "起笔太慢");
    v.apply_middle_stroke(Instant::now(), trace(&[(0, 0), (1, 1)]), false);
    check_round_feedback(v, "太短");
    v.apply_middle_stroke(
        Instant::now(),
        trace(&[(0, 0), (10, 20), (20, 0), (20, 2), (22, 2), (22, 4)]),
        false,
    );
    check_round(v, paste, 1, 4);
    check_round_feedback(v, "收笔多了回钩");
    let rounded = [
        (0, 0),
        (48, 52),
        (54, 58),
        (60, 60),
        (66, 58),
        (72, 50),
        (80, 21),
    ];
    v.apply_middle_stroke(Instant::now(), trace(&rounded), false);
    check_round(v, paste, 2, 5);
    assert_eq!(v.practice_matches(), [(paste, GESTURE_ACCEPT)]);
    check_round_feedback(v, "两边不等长的尖角");
    v.apply_middle_stroke(
        Instant::now(),
        trace(&[(0, 0), (55, 60), (70, 58), (80, 21)]),
        false,
    );
    check_round(v, paste, 2, 6);
    assert!(v.practice_matches().is_empty());
    let previous = Instant::now();
    draw_review_stroke(v, &[[0, 0], [10, 20], [20, 0]], cx);
    v.apply_middle_stroke(previous, good(), true);
    check_round(v, paste, 3, 7);
    check_round_feedback(v, "命中");
    v.set_practice_target(None, cx);
    v.apply_middle_stroke(Instant::now(), good(), true);
    assert_eq!(
        v.home.practice.as_ref().unwrap().pad.start,
        StrokeStart::Normal
    );
}

fn check_paste_hook(v: &mut Workspace, paste: u64, cx: &mut Context<Workspace>) {
    let hook = [[0, 0], [10, 20], [20, 0], [20, 2], [22, 2], [22, 4]];
    let direct = [[0, 0], [10, 20], [20, 0], [22, 4]];
    let full = GestureShape::from_polyline(&direct.map(|[x, y]| (x, y))).unwrap();
    v.set_practice_target(Some(paste), cx);
    for _ in 0..2 {
        draw_review_stroke(v, &hook, cx);
        assert!(v.practice_matches().is_empty());
        check_round_feedback(v, "收笔多了回钩");
        assert!(v.practice_suggestion().is_none());
    }
    check_round(v, paste, 0, 2);

    // 两笔采样结果相同，松手直接到达末点仍能命中。再用两笔正常漏判触发整轮回放。
    draw_review_stroke(v, &direct, cx);
    assert_eq!(v.home.practice.as_ref().unwrap().pad.shape, Some(full));
    let matches = v.practice_matches();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].0, paste);
    check_round(v, paste, 1, 3);
    for route in &PASTE_MISSES {
        draw_review_stroke(v, route, cx);
    }
    let suggestion = v.practice_suggestion().unwrap();
    assert_eq!(
        (suggestion.before, suggestion.after, suggestion.total),
        (1, 3, 5)
    );
    check_round(v, paste, 1, 5);

    draw_review_stroke(v, &hook, cx);
    v.set_practice_target(None, cx);
    check_round_feedback(v, "收笔多了回钩");
    assert_eq!(v.replacement_stroke(), Some(full));
}

fn check_backspace_release(v: &mut Workspace, back: u64, cx: &mut Context<Workspace>) {
    let drift = [[20, 12], [0, 12], [0, 0], [0, 1], [1, 2], [0, 3]];
    v.set_practice_target(Some(back), cx);
    for _ in 0..2 {
        draw_review_stroke(v, &drift, cx);
        let matches = v.practice_matches();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, back);
        check_round_feedback(v, "已忽略松手偏移");
        assert!(v.practice_suggestion().is_none());
    }
    check_round(v, back, 2, 2);
    v.set_practice_target(None, cx);
    // 只在识别时忽略收尾，手工保存仍保留最后 3 px。
    let full = GestureShape::from_polyline(&[(20, 12), (0, 12), (0, 0), (0, 3)]).unwrap();
    assert_eq!(v.replacement_stroke(), Some(full));

    // 松手位置相同，但采样间隔内曾反向 4 px，不能再按轻微偏移处理。
    let hook = [[20, 12], [0, 12], [0, 0], [0, 2], [0, -2], [0, 3]];
    v.set_practice_target(Some(back), cx);
    draw_review_stroke(v, &hook, cx);
    assert!(v.practice_matches().is_empty());
    check_round_feedback(v, "未命中");
    check_round(v, back, 0, 1);
}

fn check_corner_release(
    v: &mut Workspace,
    back: u64,
    body: &[[i32; 2]],
    cx: &mut Context<Workspace>,
) {
    let [x, y] = body[0];
    let mut trace = omnitrigger_core::GestureTrace::new((x, y));
    for &[x, y] in &body[1..] {
        trace.push((x, y));
    }
    v.set_practice_target(Some(back), cx);
    for dy in 1..=4 {
        draw_review_stroke(v, &[body, &[[0, dy]]].concat(), cx);
        let matches = v.practice_matches();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, back);
        check_round_feedback(v, "已忽略直角手势的抖动和松手偏移");
        assert!(v.practice_suggestion().is_none());

        // 极短回拉可能在采样时已被合并，画板仍应保留核心返回的完整形状。
        let mut stroke = trace.clone();
        stroke.push((0, dy));
        let pad = &v.home.practice.as_ref().unwrap().pad;
        assert_eq!(pad.shape, Some(stroke.shape().unwrap()));
    }
    check_round(v, back, 4, 4);
    v.set_practice_target(None, cx);
    trace.push((0, 4));
    assert_eq!(v.replacement_stroke(), Some(trace.shape().unwrap()));

    v.set_practice_target(Some(back), cx);
    draw_review_stroke(v, &[body, &[[2, 0], [2, 1], [2, 3]]].concat(), cx);
    assert!(v.practice_matches().is_empty());
    check_round_feedback(v, "未命中");
    check_round(v, back, 0, 1);
}

fn draw_short_v(v: &mut Workspace, cx: &mut Context<Workspace>) {
    for input in [
        PadInput::Start(point(px(0.), px(0.)), 2.),
        PadInput::Move(point(px(4.), px(7.)), 2.),
        PadInput::Move(point(px(8.), px(0.)), 2.),
        PadInput::End(Some((point(px(8.), px(2.)), 2.))),
    ] {
        v.review_gesture_input(input, cx);
    }
}

fn check_saved_paste_correction(
    v: &mut Workspace,
    preview: &Preview,
    full: GestureShape,
    hint: &str,
) {
    let paste = preview.ids[1];
    assert_eq!(v.replacement_stroke(), Some(full));
    let matches = v.practice_matches();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].0, paste);
    let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &matches);
    assert!(feedback.text.contains(hint), "{}", feedback.text);
    assert!(feedback.reference.is_none());

    // 完整笔迹有自己的绑定时，不能混入忽略起笔或松手偏移后的候选。
    let mut live = preview.next.clone();
    let mut extra = preview.after(paste).unwrap().clone();
    extra.spec.id = 1000;
    let Activation::Gesture { shape, .. } = &mut extra.spec.activation else {
        panic!("夹具应为手势");
    };
    *shape = full;
    live.push(extra);
    v.triggers.replace_bindings(live);
    let exact = v.practice_matches();
    assert_eq!(exact, [(1000, 1000)]);
    let feedback = v.feedback(v.home.practice.as_ref().unwrap(), &exact);
    assert!(!feedback.text.contains("忽略"));
    assert!(feedback.reference.is_none());
    assert_eq!(v.replacement_stroke(), Some(full));
    v.triggers.replace_bindings(preview.next.clone());
}

fn draw_corner(v: &mut Workspace, width: f32, cx: &mut Context<Workspace>) {
    for input in [
        PadInput::Start(point(px(width), px(100.)), 1.),
        PadInput::Move(point(px(0.), px(100.)), 1.),
        PadInput::End(Some((point(px(0.), px(0.)), 1.))),
    ] {
        v.review_gesture_input(input, cx);
    }
}

fn right() -> GestureShape {
    GestureShape::from_polyline(&[(0, 0), (100, 0)]).unwrap()
}

// 在归一化的水平线上，前后半段向相反方向等距偏移，得到精确的边界分数。
pub(super) fn gesture(button: &str, score: i32) -> Value {
    let offset = 1000 - score;
    let shape: Vec<_> = right()
        .points()
        .iter()
        .map(|&(x, _)| [i32::from(x), if x < 0 { -offset } else { offset }])
        .collect();
    json!({
        "message":"复制", "enabled":true, "held":[],
        "activation":{"kind":"gesture","value":{"button":{"kind":button},"shape":shape}},
        "action":{"kind":"send_shortcut","keys":[162,67]}
    })
}

#[test]
fn only_running_unprefixed_left_mouse_bindings_block_drawing() {
    let preview = draft(vec![gesture("left", 1000)]);
    let mut left = preview.after(preview.ids[0]).unwrap().clone();
    let blocked = |b: &Binding| needs_pause(Listener::Listening, std::slice::from_ref(b));
    assert!(blocked(&left));
    assert!(!needs_pause(Listener::Paused, std::slice::from_ref(&left)));
    left.enabled = false;
    assert!(!blocked(&left));
    left.enabled = true;
    left.spec.held.push(Button::Key(162));
    assert!(!blocked(&left));
    left.spec.held = vec![Button::Mouse(MouseButton::Left)];
    left.spec.activation = Activation::Press(Button::Mouse(MouseButton::Right));
    assert!(!blocked(&left));
}

#[test]
fn drawing_compares_direction_across_buttons_and_scopes_in_preview_order() {
    let mut scoped = gesture("middle", 1000);
    scoped["process_scope"] = json!({"allow":["editor.exe"]});
    let mut preview = draft(vec![gesture("right", 1000), scoped]);
    preview.ids.reverse();
    assert!(has_gestures(&preview));
    assert_eq!(
        compare(&preview, &right()),
        [(preview.ids[0], 1000), (preview.ids[1], 1000)]
    );
    let reverse = GestureShape::from_polyline(&[(100, 0), (0, 0)]).unwrap();
    assert!(compare(&preview, &reverse).is_empty());
}

#[test]
fn compact_arc_checks_all_close_shapes_in_any_order() {
    let drawn = GestureShape::from_polyline(&SMALL_C.map(|[x, y]| (x, y))).unwrap();
    let [a, b, c] = [75, 84, 93].map(|w| {
        GestureShape::from_polyline(&[(w, 0), (20, 0), (0, 30), (0, 70), (20, 100), (w, 100)])
            .unwrap()
    });
    assert!(a.same_template(&b) && b.same_template(&c) && !a.same_template(&c));
    let check = |routes: &[GestureShape]| {
        let candidates = || (1..).zip(routes.iter().copied());
        assert_eq!(
            rank(candidates(), &drawn, GestureEnding::Normal).len(),
            routes.len()
        );
        compare_stroke(
            candidates,
            &drawn,
            &[],
            StrokeStart::CompactArc,
            GestureEnding::Normal,
        )
        .0
    };
    assert_eq!(check(&[a, a, b]).len(), 3);
    assert_eq!(check(&[b, c]).len(), 2);
    for routes in [[a, b, c], [b, a, c], [c, b, a]] {
        assert!(check(&routes).is_empty());
    }
}

#[test]
fn practice_uses_the_runtime_score_for_a_shorter_first_leg() {
    let template = GestureShape::from_polyline(&[(200, 100), (0, 100), (0, 0)]).unwrap();
    let drawn = GestureShape::from_polyline(&[(100, 100), (0, 100), (0, 0)]).unwrap();
    assert!(template.similarity(&drawn) < GESTURE_ACCEPT);
    let score = template.match_score(&drawn);
    assert!(score >= GESTURE_ACCEPT);
    assert_eq!(
        rank([(1, template)].into_iter(), &drawn, GestureEnding::Normal),
        [(1, score)]
    );
}

#[test]
fn acceptance_and_distance_from_the_best_are_both_inclusive() {
    for (best, close, outside) in [(759, 700, 699), (1000, 940, 939)] {
        let preview = draft(vec![
            gesture("right", close),
            gesture("middle", outside),
            gesture("left", best),
        ]);
        assert_eq!(
            compare(&preview, &right()),
            [
                (preview.ids[2], best as u16),
                (preview.ids[0], close as u16)
            ]
        );
    }
}

#[test]
fn two_similar_misses_are_needed_within_the_same_replay_window() {
    use practice::{Outcome, Round};
    let preview = draft(vec![gesture("middle", 655)]);
    let mut round = Round::new(preview.after(preview.ids[0]).unwrap().clone());
    let mut pad = GestureDraft::default();
    pad.load(Some(right()));
    round.remember(&pad, Outcome::Miss, true, &preview.next);
    assert!(round.replay.suggestion.is_none());
    round.remember(&pad, Outcome::Miss, true, &preview.next);
    let candidate = round.replay.suggestion.unwrap();
    assert_eq!(candidate.drawn, right());
    assert_eq!(
        (candidate.before, candidate.after, candidate.total),
        (0, 2, 2)
    );
    pad.load(None);
    for _ in 0..10 {
        round.remember(&pad, Outcome::Miss, true, &preview.next);
    }
    let latest = round.replay.suggestion.unwrap();
    assert_eq!((latest.before, latest.after, latest.total), (0, 2, 12));
    round.remember(&pad, Outcome::Miss, true, &preview.next);
    assert!(round.replay.suggestion.is_none());
}

#[test]
fn competing_actions_and_unrelated_strokes_do_not_teach_a_shortcut() {
    use practice::{Outcome, Round};
    for (score, enabled) in [(640, true), (1000, false), (1000, true)] {
        // 同一鼠标键上的应用专用手势也可能与全局手势一起生效。
        let mut other = gesture("middle", score);
        other["process_scope"] = json!({"allow":["editor.exe"]});
        other["action"]["keys"] = json!([162, 86]);
        other["enabled"] = json!(enabled);
        let preview = draft(vec![gesture("middle", 655), other]);
        let mut round = Round::new(preview.after(preview.ids[0]).unwrap().clone());
        let mut pad = GestureDraft::default();
        for drawn in [right(), right().reversed()] {
            pad.load(Some(drawn));
            let empty = compare(&preview, &drawn).is_empty();
            for _ in 0..2 {
                round.remember(&pad, Outcome::Miss, empty, &preview.next);
                assert!(round.replay.suggestion.is_none());
            }
        }
    }
}

#[test]
fn adding_a_drawing_must_not_turn_another_action_into_a_choice() {
    use practice::{Outcome, Round};
    // 试画位于新画法与另一条操作的正中间，距两者各 210 个归一化单位。
    let mut other = gesture("middle", 1420);
    other["action"]["keys"] = json!([162, 86]);
    let preview = draft(vec![gesture("middle", 655), other]);
    let mut round = Round::new(preview.after(preview.ids[0]).unwrap().clone());
    let mut pad = GestureDraft::default();
    pad.load(Some(right()));
    for _ in 0..2 {
        round.remember(&pad, Outcome::Miss, true, &preview.next);
    }
    let suggested = round.replay.suggestion.unwrap();
    let midway = draft(vec![gesture("middle", 1210)]);
    let drawn = shape(midway.after(midway.ids[0]).unwrap()).unwrap();
    assert_eq!(compare(&preview, &drawn), [(preview.ids[1], 790)]);
    assert_eq!(suggested.drawn.match_score(&drawn), 790);
    pad.load(Some(drawn));
    round.remember(&pad, Outcome::Miss, false, &preview.next);
    assert!(round.replay.suggestion.is_none());
}

#[test]
fn practice_round_counts_actions_once_and_distinguishes_choices_from_misses() {
    use practice::{Outcome, Round};
    let mut other = gesture("middle", 600);
    other["action"]["keys"] = json!([162, 86]);
    let preview = draft(vec![gesture("middle", 1000), gesture("middle", 800), other]);
    let (first, alias, different) = (preview.ids[0], preview.ids[1], preview.ids[2]);
    let lookup = |id| preview.after(id);
    let mut round = Round::new(lookup(first).unwrap().clone());
    assert_eq!(round.summary(), "本轮还未试画");
    let both = [(first, 850), (alias, 810)];
    assert_eq!(round.outcome(&both, lookup), Outcome::Hit);
    assert_eq!(round.outcome(&[(alias, 950)], lookup), Outcome::Hit);
    assert_eq!(round.outcome(&[(different, 950)], lookup), Outcome::Miss);
    assert_eq!(round.outcome(&[], lookup), Outcome::Miss);
    let mixed = [(different, 900), (first, 875)];
    assert_eq!(round.outcome(&mixed, lookup), Outcome::Choice);
    for result in [&both[..], &mixed, &[(alias, 910)]] {
        round.record(round.outcome(result, lookup));
    }
    assert_eq!(round.summary(), "命中 2/3 · 67%");
}

#[test]
fn unrelated_buttons_cannot_block_or_claim_a_new_practice_stroke() {
    use practice::{Outcome, Round};
    for (score, enabled) in [(640, true), (1000, false), (1000, true)] {
        let mut other = gesture("right", score);
        other["enabled"] = json!(enabled);
        let preview = draft(vec![gesture("middle", 655), other]);
        let mut round = Round::new(preview.after(preview.ids[0]).unwrap().clone());
        assert!(!round.accepts(preview.after(preview.ids[1]).unwrap()));
        let mut pad = GestureDraft::default();
        pad.load(Some(right()));
        for _ in 0..2 {
            round.remember(&pad, Outcome::Miss, true, &preview.next);
        }
        let candidate = round.replay.suggestion.unwrap();
        assert_eq!(candidate.id, preview.ids[0]);
        assert_eq!(
            (candidate.before, candidate.after, candidate.total),
            (0, 2, 2)
        );
    }
}

#[test]
fn practice_miss_only_suggests_drawings_for_the_selected_action() {
    let mut other = gesture("right", 699);
    other["action"]["keys"] = json!([162, 86]);
    let preview = draft(vec![gesture("middle", 600), other]);
    let selected = preview.after(preview.ids[0]).unwrap();
    let round = practice::Round::new(selected.clone());
    let candidates = || templates(Some(&preview), &[]);
    let free = advice::miss(candidates(), &right(), GestureEnding::Normal);
    assert!(free.text.contains("69.9%"));
    let focused = round.miss(candidates(), &right(), GestureEnding::Normal);
    assert!(focused.text.contains("60.0%"));
    assert!(focused.reference.is_none());
}

#[test]
fn practice_explains_both_directions_of_a_gap_mismatch() {
    let circle = [
        (100, 50),
        (90, 20),
        (50, 0),
        (10, 20),
        (0, 50),
        (10, 80),
        (50, 100),
        (90, 80),
        (100, 50),
    ];
    let open = GestureShape::from_polyline(&circle[1..circle.len() - 1]).unwrap();
    let closed = GestureShape::from_polyline(&circle).unwrap();
    for (template, drawn, hint) in [(open, closed, "太近"), (closed, open, "开口偏大")] {
        let mut change = gesture("middle", 1000);
        change["activation"]["value"]["shape"] = json!(template.points());
        let preview = draft(vec![change]);
        assert!(compare(&preview, &drawn).is_empty());
        let feedback = advice::miss(
            templates(Some(&preview), &[]),
            &drawn,
            GestureEnding::Normal,
        );
        assert_eq!(feedback.reference, Some(template));
        assert!(feedback.text.contains(hint), "{}", feedback.text);
    }
}

#[test]
fn near_miss_shows_the_actual_score_and_only_the_current_reference() {
    let mut preview = draft(vec![gesture("right", 699), gesture("middle", 630)]);
    let target = shape(preview.after(preview.ids[0]).unwrap()).unwrap();
    let feedback = advice::miss(
        templates(Some(&preview), &[]),
        &right(),
        GestureEnding::Normal,
    );
    assert_eq!(feedback.reference, Some(target));
    assert!(feedback.text.contains("69.9%"));
    assert!(feedback.text.contains("70%"));
    assert!(compare(&preview, &right()).is_empty());

    let saved = preview.next.clone();
    preview.ids.remove(0);
    let feedback = advice::miss(
        templates(Some(&preview), &saved),
        &right(),
        GestureEnding::Normal,
    );
    assert!(feedback.text.contains("63.0%"));
    preview.undo = true;
    let feedback = advice::miss(
        templates(Some(&preview), &saved),
        &right(),
        GestureEnding::Normal,
    );
    assert!(feedback.reference.is_none());
    let feedback = advice::miss(templates(None, &saved), &right(), GestureEnding::Normal);
    assert_eq!(feedback.reference, Some(target));
}

#[test]
fn another_action_just_below_the_example_cutoff_still_makes_advice_ambiguous() {
    let mut paste = gesture("middle", 579);
    paste["action"]["keys"] = json!([162, 86]);
    let preview = draft(vec![gesture("right", 630), paste]);
    let feedback = advice::miss(
        templates(Some(&preview), &[]),
        &right(),
        GestureEnding::Normal,
    );
    assert!(feedback.reference.is_none());
}

#[test]
fn close_examples_require_the_same_shortcut_and_timing_not_just_a_name() {
    let preview = draft(vec![gesture("middle", 1000), gesture("right", 1000)]);
    let mut live = preview.next;
    let reverse = right().reversed();
    let explain =
        |saved: &[Binding]| advice::miss(templates(None, saved), &reverse, GestureEnding::Normal);
    let feedback = explain(&live);
    assert_eq!(feedback.reference, Some(right()));
    assert!(feedback.text.contains("反了"));
    live.reverse();
    assert_eq!(explain(&live).text, feedback.text);
    let ActionSpec::SendShortcut(keys) = &mut live[0].action else {
        unreachable!()
    };
    keys.timing.key_down_delay_ms = 10;
    assert!(explain(&live).reference.is_none());
    live[0].enabled = false;
    assert_eq!(explain(&live).reference, Some(right()));

    let down = GestureShape::from_polyline(&[(0, 0), (0, 100)]).unwrap();
    let unrelated = advice::miss(templates(None, &live), &down, GestureEnding::Normal);
    assert!(unrelated.reference.is_none());
    assert!(!unrelated.text.contains("复制"));
}

#[test]
fn disabled_unchanged_and_undo_gestures_are_not_offered() {
    let mut disabled = gesture("middle", 1000);
    disabled["enabled"] = json!(false);
    let mut preview = draft(vec![gesture("right", 1000), disabled]);
    assert_eq!(compare(&preview, &right()), [(preview.ids[0], 1000)]);
    preview.undo = true;
    assert!(!has_gestures(&preview));
    assert!(compare(&preview, &right()).is_empty());

    // 启用的手势仍在完整配置中，但本次变更只包含停用项。
    preview.undo = false;
    preview.ids.remove(0);
    assert!(!has_gestures(&preview));
    assert!(compare(&preview, &right()).is_empty());
}
