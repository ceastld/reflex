//! 无工作区的交互式动作入口。所有脚本和等待仍由原有动作服务处理。
use gpui::{div, prelude::*, App, Application, Context, Window, WindowOptions};
use std::sync::mpsc;

struct Preview;
impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn unavailable() -> String {
    serde_json::json!({"status":"failed","error":{"code":"ui_unavailable",
        "message":"无法启动交互窗口，或窗口宿主已退出。","effect_state":"unknown"}})
    .to_string()
}

pub fn run_interactive(arguments: Vec<String>, test_data: bool) -> Result<String, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    Application::new()
        .with_assets(crate::Assets)
        .run(move |cx: &mut App| {
            // 最后一个可见窗口关闭后，仍要等待脚本处理结果和提交最终回执。
            if cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |_, cx| cx.new(|_| Preview),
                )
                .is_err()
            {
                cx.quit();
                return;
            }
            crate::message_input::init(cx);
            super::init(test_data, cx);
            cx.spawn(async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        crate::action_packages::cli(&arguments, test_data, None)
                            .unwrap_or_else(|| Err(unavailable()))
                    })
                    .await;
                let _ = tx.send(result);
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    rx.try_recv().unwrap_or_else(|_| Err(unavailable()))
}
