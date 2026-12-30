use super::*;
use std::cell::{Cell, RefCell};

mod typed;

const URL: &str = "https://example.test/文章?a=1&b=%23#section";

#[test]
fn focus_loss_during_connect_survives_return_and_sanitized_host_errors() {
    let active = Cell::new(true);
    let reads = Cell::new(0);
    let result = with_original(
        &CancellationToken::new(),
        || active.get(),
        |current| {
            selection::capture_with::<()>(
                u32::MAX,
                "editor.exe",
                || current().is_ok(),
                || {
                    reads.set(reads.get() + 1);
                    Ok(URL.into())
                },
                || {
                    current()?;
                    active.set(false);
                    assert!(current().is_err());
                    active.set(true);
                    assert!(current().is_err());
                    Err("PRIVATE".into())
                },
            )
        },
    );
    assert_eq!(
        result.unwrap_err(),
        crate::selection_actions::MENU_TARGET_CHANGED
    );
    assert_eq!(reads.get(), 1);
}

#[test]
fn cancellation_stops_capture_before_and_during_connect() {
    let token = CancellationToken::new();
    let result = with_original::<()>(
        &token,
        || true,
        |current| {
            current()?;
            token.cancel();
            assert_eq!(current().unwrap_err(), CANCELLED);
            Err("PRIVATE".into())
        },
    );
    assert_eq!(result.unwrap_err(), CANCELLED);
    let stopped = with_original::<()>(&token, || panic!(), |_| panic!());
    assert_eq!(stopped.unwrap_err(), CANCELLED);
}

#[derive(Default)]
struct Fixture {
    loads: Cell<usize>,
    writes: RefCell<Vec<(String, String, Option<String>)>>,
    moved: bool,
    lost: bool,
}

impl Store for Fixture {
    fn folders(&self) -> Result<Vec<Folder>, String> {
        self.loads.set(self.loads.get() + 1);
        Ok(vec![Folder {
            id: "chosen".into(),
            label: if self.moved && self.loads.get() > 1 {
                "已移动"
            } else {
                "目录"
            }
            .into(),
        }])
    }

    fn add_files(&self, _: &[String], _: &[bool], _: Option<&Folder>) -> Result<(), String> {
        panic!("链接核对不能提交文件")
    }

    fn add(&self, link: Link<'_>) -> Result<(), String> {
        self.writes.borrow_mut().push((
            link.title.into(),
            link.url.into(),
            link.folder.map(|f| f.id.clone()),
        ));
        if self.lost {
            return Err("未确认".into());
        }
        Ok(())
    }
}

fn simulate(store: &Fixture, run: impl FnOnce(Prompt) + Send) -> Result<&'static str, String> {
    let (show, receive) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || run(receive.recv_timeout(Duration::from_secs(3)).unwrap()));
        review(
            store,
            Subject::Link {
                title: "原始网页".into(),
                url: URL.into(),
            },
            show,
            CancellationToken::new(),
            Instant::now() + Duration::from_secs(3),
        )
    })
}

fn save(parent: Option<&str>) -> Decision {
    Decision::Save {
        title: " 编辑后 ".into(),
        parent_id: parent.map(str::to_owned),
    }
}

#[test]
fn selected_address_is_preserved_and_requires_a_separate_save() {
    let store = Fixture::default();
    let address = "HTTPS://ExAmPle.Test:443/文章?q=%2f%20#Top";
    for confirm in [false, true] {
        let (host, title, url) = selection::capture_with(
            u32::MAX - 1,
            "editor.exe",
            || true,
            || Ok(address.into()),
            || Ok((1, &store)),
        )
        .unwrap();
        assert_eq!(title, "example.test");
        assert_eq!(url, address);
        assert!(store.writes.borrow().is_empty());
        let (show, receive) = mpsc::channel::<Prompt>();
        let result = std::thread::scope(|scope| {
            scope.spawn(move || {
                let form = receive.recv_timeout(Duration::from_secs(3)).unwrap();
                assert_eq!(
                    form.subject,
                    Subject::Link {
                        title: "example.test".into(),
                        url: address.into()
                    }
                );
                form.request
                    .send(if confirm {
                        save(None)
                    } else {
                        Decision::Cancel
                    })
                    .unwrap();
            });
            review(
                host,
                Subject::Link { title, url },
                show,
                CancellationToken::new(),
                Instant::now() + Duration::from_secs(3),
            )
        });
        assert_eq!(result.unwrap(), if confirm { SAVED } else { CANCELLED });
    }
    assert_eq!(store.loads.get(), 0);
    assert_eq!(
        *store.writes.borrow(),
        vec![("编辑后".to_owned(), address.to_owned(), None)]
    );
}

#[test]
fn root_confirmation_uses_the_captured_url_once_and_does_not_read_favorites() {
    let store = Fixture::default();
    assert_eq!(
        simulate(&store, |form| {
            assert_eq!(
                form.subject,
                Subject::Link {
                    title: "原始网页".into(),
                    url: URL.into()
                }
            );
            form.request.send(save(None)).unwrap();
            let _ = form.request.send(save(None));
        })
        .unwrap(),
        SAVED
    );
    assert_eq!(store.loads.get(), 0);
    assert_eq!(
        *store.writes.borrow(),
        vec![("编辑后".to_owned(), URL.to_owned(), None)]
    );
}

#[test]
fn close_cancel_timeout_and_stale_destination_do_not_write() {
    let store = Fixture {
        moved: true,
        ..Default::default()
    };
    assert_eq!(
        simulate(&store, |form| form.request.send(Decision::Cancel).unwrap()).unwrap(),
        CANCELLED
    );
    assert_eq!(simulate(&store, drop).unwrap_err(), CLOSED);
    assert_eq!(
        simulate(&store, |form| form
            .request
            .send(save(Some("chosen")))
            .unwrap())
        .unwrap_err(),
        CHANGED
    );
    assert_eq!(store.loads.get(), 0);
    assert_eq!(
        simulate(&store, |form| {
            form.request.send(Decision::LoadFolders).unwrap();
            let rows = form.folders.recv().unwrap().unwrap();
            assert_eq!(rows[0].label, "目录");
            form.request.send(save(Some(&rows[0].id))).unwrap();
        })
        .unwrap_err(),
        CHANGED
    );
    let (show, _rx) = mpsc::channel();
    assert_eq!(
        review(
            &store,
            Subject::Link {
                title: "标题".into(),
                url: URL.into()
            },
            show,
            CancellationToken::new(),
            Instant::now()
        )
        .unwrap_err(),
        EXPIRED
    );
    assert!(store.writes.borrow().is_empty());
}

#[test]
fn selected_folder_is_checked_again_and_unknown_results_are_not_replayed() {
    let store = Fixture {
        lost: true,
        ..Default::default()
    };
    assert_eq!(
        simulate(&store, |form| {
            form.request.send(Decision::LoadFolders).unwrap();
            let rows = form.folders.recv().unwrap().unwrap();
            form.request.send(save(Some(&rows[0].id))).unwrap();
        })
        .unwrap_err(),
        "未确认"
    );
    assert_eq!(store.loads.get(), 2);
    assert_eq!(
        *store.writes.borrow(),
        vec![("编辑后".to_owned(), URL.to_owned(), Some("chosen".into()))]
    );
}

#[test]
fn invalid_or_misleading_page_metadata_is_not_sent() {
    for title in [" ", "伪造\n标题", "伪\u{202e}造", &"🦀".repeat(257)] {
        assert!(!valid_title(title));
    }
    assert!(valid_title(&"🦀".repeat(256)));
    for url in [
        "",
        "file:///tmp/a",
        "https://user:pwd@private.test",
        "https://a.test/\u{202e}b",
        &format!("https://a.test/{}", "a".repeat(8192)),
    ] {
        assert!(!valid_url(url));
        let (show, rx) = mpsc::channel();
        assert_eq!(
            review(
                &Fixture::default(),
                Subject::Link {
                    title: "网页".into(),
                    url: url.into()
                },
                show,
                CancellationToken::new(),
                Instant::now()
            )
            .unwrap_err(),
            BAD_PAGE
        );
        assert!(rx.try_recv().is_err());
    }
}
