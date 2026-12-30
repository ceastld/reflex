use super::*;

fn registered_peer(allowed: bool) -> Result<Option<Peer>, String> {
    if !allowed {
        return Err("只允许发行版".into());
    }
    Ok(Some(Peer {
        pid: 42,
        registration: Some(
            serde_json::from_value(json!({
                "schemaVersion": 1, "profile": "debug", "apiPort": PORT,
                "executable": "synthetic", "dataRoot": "synthetic"
            }))
            .unwrap(),
        ),
    }))
}

#[test]
fn running_before_listening_accepts_a_registered_host_only_for_actions() {
    for allow_registered in [true, false] {
        let mut probes = Vec::new();
        let result = wait_for_listener(
            allow_registered,
            &|| Ok(()),
            |allowed| {
                probes.push(allowed);
                if probes.len() < 3 {
                    Ok(None)
                } else {
                    registered_peer(allowed)
                }
            },
            || Ok(true),
            || panic!("已有进程时不核验待启动文件"),
            || panic!("已有进程时不再次启动"),
            || Ok(()),
        );
        assert_eq!(probes, [allow_registered; 3]);
        if allow_registered {
            assert!(result.unwrap().registration.is_some());
        } else {
            assert_eq!(result.err().as_deref(), Some("只允许发行版"));
        }
    }
}

#[test]
fn cold_start_is_single_and_only_the_installed_listener_can_complete_it() {
    for registered in [true, false] {
        let mut probes = Vec::new();
        let mut starts = 0;
        let result = wait_for_listener(
            true,
            &|| Ok(()),
            |allowed| {
                probes.push(allowed);
                if probes.len() < 4 {
                    Ok(None)
                } else if registered {
                    registered_peer(allowed)
                } else {
                    Ok(Some(Peer {
                        pid: 7,
                        registration: None,
                    }))
                }
            },
            || Ok(false),
            || Ok(()),
            || {
                starts += 1;
                Ok(())
            },
            || Ok(()),
        );
        assert_eq!(probes, [true, true, false, false]);
        assert_eq!(starts, 1);
        if registered {
            assert_eq!(result.err().as_deref(), Some("只允许发行版"));
        } else {
            assert_eq!(result.unwrap().pid, 7);
        }
    }
}

#[test]
fn listener_appearing_during_installation_verification_prevents_launch() {
    let mut probes = 0;
    let peer = wait_for_listener(
        true,
        &|| Ok(()),
        |allowed| {
            probes += 1;
            if probes == 1 {
                Ok(None)
            } else {
                registered_peer(allowed)
            }
        },
        || Ok(false),
        || Ok(()),
        || panic!("核验期间已有监听方"),
        || panic!("已有可核验的监听方，不能另选实例"),
    )
    .unwrap();
    assert_eq!(peer.pid, 42);
}

#[test]
fn timeout_and_identity_errors_are_terminal() {
    for timeout in [true, false] {
        let mut probes = 0;
        let result = wait_for_listener(
            true,
            &|| Ok(()),
            |_| {
                probes += 1;
                match probes {
                    1 => Ok(None),
                    2 => Err("身份不符".into()),
                    _ => panic!("不能继续等待其他监听方"),
                }
            },
            || Ok(true),
            || panic!(),
            || panic!(),
            || {
                if timeout {
                    Err("超时".into())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(
            result.err().as_deref(),
            Some(if timeout { "超时" } else { "身份不符" })
        );
    }
}

#[test]
fn losing_the_target_during_verification_prevents_even_a_background_start() {
    let current = std::cell::Cell::new(true);
    let result = wait_for_listener(
        true,
        &|| {
            if current.get() {
                Ok(())
            } else {
                Err("已切换窗口".into())
            }
        },
        |_| Ok(None),
        || Ok(false),
        || {
            current.set(false);
            Ok(())
        },
        || panic!("校验安装时切走，不再启动宿主"),
        || panic!("不应继续等待"),
    );
    assert_eq!(result.err().as_deref(), Some("已切换窗口"));
}

#[test]
fn a_target_lost_while_waiting_for_the_port_cannot_resume_on_return() {
    use std::cell::Cell;
    for started_elsewhere in [false, true] {
        let active = Cell::new(true);
        let mut starts = 0;
        let mut waits = 0;
        let mut polls = 0;
        let result = wait_for_listener(
            true,
            &|| {
                if active.get() {
                    Ok(())
                } else {
                    Err("原窗口已失焦".into())
                }
            },
            |_| {
                polls += 1;
                Ok(None)
            },
            || Ok(started_elsewhere),
            || Ok(()),
            || {
                starts += 1;
                Ok(())
            },
            || {
                waits += 1;
                active.set(waits != 1);
                assert!(waits < 3);
                Ok(())
            },
        );
        assert_eq!(result.err().as_deref(), Some("原窗口已失焦"));
        assert_eq!(waits, 1);
        assert_eq!(starts, usize::from(!started_elsewhere));
        assert_eq!(polls, starts + 1);
    }
}

#[test]
fn clipboard_wait_stops_on_the_first_observed_switch_even_if_focus_returns() {
    use std::cell::Cell;
    for source in [
        InvocationSource::QuickSearch,
        InvocationSource::Action,
        InvocationSource::PanelButton,
    ] {
        for verb in [
            Verb::ClipToggle,
            Verb::ClipShow,
            Verb::ClipboardMenu,
            Verb::SearchClipboard,
        ] {
            let foreground = Cell::new(true);
            let mut replies = [health::State::Busy, health::State::Ready].into_iter();
            let current = || {
                source.check_target(verb, || {
                    if foreground.replace(true) {
                        Ok(())
                    } else {
                        Err("原窗口已切换".into())
                    }
                })
            };
            let result = health::when_free(
                &current,
                || Ok(replies.next().unwrap()),
                || {
                    foreground.set(false);
                    Ok(())
                },
            );
            let expected = if source == InvocationSource::PanelButton {
                crate::panel_direct::TARGET_CHANGED
            } else {
                crate::selection_actions::MENU_TARGET_CHANGED
            };
            assert_eq!(result.unwrap_err(), expected);
            assert!(foreground.get());
            assert_eq!(replies.len(), 1);
        }
    }
}
