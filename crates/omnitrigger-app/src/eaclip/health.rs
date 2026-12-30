//! 只重试无副作用的健康检查。忙回执不能用来证明宿主身份或窗口已经就绪。
use super::{HOST_BUSY, PORT};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Busy,
    Starting,
    Ready,
}

pub(super) fn validate(data: &Value, pid: u32, debug: bool) -> Result<State, String> {
    const MISMATCH: &str = "本机服务与预期的 EaClip 实例不匹配，已取消连接。";
    if data["service"] != "intellitools-cliphost-tauri"
        || data["apiPort"] != PORT
        || data["processId"] != pid
        || data.get("isDebugConfiguration").is_some_and(|v| v != debug)
    {
        return Err(MISMATCH.into());
    }
    // EaClip 的业务锁被占用时，HTTP 200 只返回基本身份和忙标志，可能没有构建类型。
    if let Some(busy) = data.get("stateBusy") {
        if busy == true && data["ok"] == false && data["windowRuntimeReady"] == false {
            return Ok(State::Busy);
        }
        if busy != false {
            return Err(MISMATCH.into());
        }
    }
    if data["ok"] != true || data["isDebugConfiguration"] != debug {
        return Err(MISMATCH.into());
    }
    match data["windowRuntimeReady"].as_bool() {
        Some(true) => Ok(State::Ready),
        Some(false) => Ok(State::Starting),
        None => Err("EaClip 未返回窗口状态，请更新。".into()),
    }
}

pub(super) fn when_free(
    current: &dyn Fn() -> Result<(), String>,
    mut check: impl FnMut() -> Result<State, String>,
    mut pause: impl FnMut() -> Result<(), String>,
) -> Result<bool, String> {
    loop {
        // 在每次请求前后复核原窗口。失焦要保留原错误，不能混入“宿主正忙”。
        current()?;
        let state = check()?;
        current()?;
        match state {
            State::Busy => pause().map_err(|_| HOST_BUSY)?,
            State::Starting => return Ok(false),
            State::Ready => return Ok(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn busy() -> Value {
        json!({
            "service":"intellitools-cliphost-tauri","apiPort":PORT,"processId":42,
            "ok":false,"stateBusy":true,"windowRuntimeReady":false,
            "clipboardWebViewReady":false,"panelWebViewReady":false
        })
    }

    #[test]
    fn busy_never_means_ready_and_only_the_same_peer_can_resume() {
        for debug in [true, false] {
            let mut response = busy();
            assert_eq!(validate(&response, 42, debug), Ok(State::Busy));
            response["isDebugConfiguration"] = debug.into();
            assert_eq!(validate(&response, 42, debug), Ok(State::Busy));
            assert!(validate(&response, 42, !debug).is_err());
            response["stateBusy"] = false.into();
            response["ok"] = true.into();
            for ready in [true, false] {
                response["windowRuntimeReady"] = ready.into();
                let mut sequence = [busy(), busy(), response.clone()].into_iter();
                let mut waits = 0;
                let outcome = when_free(
                    &|| Ok(()),
                    || validate(&sequence.next().unwrap(), 42, debug),
                    || {
                        waits += 1;
                        Ok(())
                    },
                );
                assert_eq!(outcome, Ok(ready));
                assert_eq!(waits, 2);
            }
            response["windowRuntimeReady"] = true.into();
            response
                .as_object_mut()
                .unwrap()
                .remove("isDebugConfiguration");
            assert!(validate(&response, 42, debug).is_err());
        }
    }

    #[test]
    fn contradictory_or_mismatched_status_stops_polling() {
        for (key, value) in [
            ("service", json!("other")),
            ("processId", json!(43)),
            ("apiPort", json!(PORT + 1)),
            ("ok", json!(true)),
            ("windowRuntimeReady", json!(true)),
            ("stateBusy", json!("true")),
            ("stateBusy", json!(false)),
            ("isDebugConfiguration", Value::Null),
        ] {
            let mut wrong = busy();
            wrong[key] = value;
            let mut sequence = [busy(), wrong].into_iter();
            let mut waits = 0;
            let result = when_free(
                &|| Ok(()),
                || validate(&sequence.next().unwrap(), 42, false),
                || {
                    waits += 1;
                    Ok(())
                },
            );
            assert!(result.is_err(), "{key}");
            assert_eq!(waits, 1);
        }
        let mut statuses = [Ok(State::Busy), Err("登记已切换".into())].into_iter();
        assert_eq!(
            when_free(&|| Ok(()), || statuses.next().unwrap(), || Ok(())),
            Err("登记已切换".into())
        );
    }

    #[test]
    fn focus_loss_is_not_retried_or_reported_as_host_busy() {
        use std::cell::Cell;
        for state in [State::Starting, State::Busy, State::Ready] {
            let current = Cell::new(true);
            let guard = || {
                if current.get() {
                    Ok(())
                } else {
                    Err("窗口已切换".into())
                }
            };
            let result = when_free(
                &guard,
                || {
                    current.set(false);
                    Ok(state)
                },
                || panic!("检测到切窗后不能等待或重试"),
            );
            assert_eq!(result.unwrap_err(), "窗口已切换");
            current.set(true);
            let mut probes = 0;
            let result = when_free(
                &guard,
                || {
                    probes += 1;
                    Ok(if probes == 1 { State::Busy } else { state })
                },
                || {
                    current.set(false);
                    Ok(())
                },
            );
            assert_eq!(result.unwrap_err(), "窗口已切换");
            assert_eq!(probes, 1);
        }
    }

    #[test]
    fn busy_uses_the_existing_wait_budget() {
        let mut polls = 0;
        let result = when_free(
            &|| Ok(()),
            || {
                polls += 1;
                Ok(State::Busy)
            },
            || Err("已超时".into()),
        );
        assert_eq!(polls, 1);
        assert_eq!(result, Err(HOST_BUSY.into()));
    }
}
