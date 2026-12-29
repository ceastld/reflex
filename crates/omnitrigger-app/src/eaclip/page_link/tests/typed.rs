use super::*;

fn submit(url: &str, title: &str, id: Option<&str>) -> Decision {
    Decision::SaveTyped {
        title: title.into(),
        url: url.into(),
        parent_id: id.map(str::to_owned),
    }
}

fn run<'a>(
    get_store: impl Fn() -> Result<&'a Fixture, String>,
    token: CancellationToken,
    answer: impl FnOnce(Prompt) + Send,
) -> Result<&'static str, String> {
    let (show, receive) = mpsc::channel::<Prompt>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let form = receive.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(form.subject, Subject::TypedLink);
            answer(form);
        });
        review_with(
            get_store,
            Subject::TypedLink,
            show,
            token,
            Instant::now() + Duration::from_secs(4),
        )
    })
}

#[test]
fn opening_and_cancelling_a_blank_form_never_contacts_the_host() {
    let result = run(
        || panic!("未选择目录和保存"),
        CancellationToken::new(),
        |form| {
            form.request.send(Decision::Cancel).unwrap();
        },
    );
    assert_eq!(result.unwrap(), CANCELLED);
    assert_eq!(
        run(|| panic!(), CancellationToken::new(), drop).unwrap_err(),
        CLOSED
    );
}

#[test]
fn typed_url_stays_verbatim_with_domain_as_default_title_or_an_edited_one() {
    let store = Fixture::default();
    let url = "HTTPS://ExAmPle.test:443/文章?path=%2f%20#Top";
    assert_eq!(
        run(
            || Ok(&store),
            CancellationToken::new(),
            |form| {
                form.request.send(submit(url, "", None)).unwrap();
                let _ = form.request.send(submit(url, "重复", None));
            }
        )
        .unwrap(),
        SAVED
    );
    assert_eq!(store.loads.get(), 0);
    assert_eq!(
        run(
            || Ok(&store),
            CancellationToken::new(),
            |form| {
                form.request.send(Decision::LoadFolders).unwrap();
                let folders = form.folders.recv().unwrap().unwrap();
                form.request
                    .send(submit(URL, " 手填标题 ", Some(&folders[0].id)))
                    .unwrap();
            }
        )
        .unwrap(),
        SAVED
    );
    assert_eq!(store.loads.get(), 2);
    assert_eq!(
        *store.writes.borrow(),
        vec![
            ("example.test".into(), url.into(), None),
            ("手填标题".into(), URL.into(), Some("chosen".into())),
        ]
    );
}

#[test]
fn invalid_input_or_replacing_another_kind_of_review_never_sends_a_link() {
    for bad in [
        "",
        " https://example.test/",
        "https://example.test/ ",
        "http://a.test\nhttps://b.test",
        "https://user:private@a.test",
        "https://a.test/%0a",
        "https://a.test/\u{200b}",
        "file:///C:/local",
        &format!("https://a.test/{}", "中".repeat(8192)),
    ] {
        let result = run(
            || panic!(),
            CancellationToken::new(),
            |form| {
                form.request.send(submit(bad, "可见标题", None)).unwrap();
            },
        );
        assert_eq!(result.unwrap_err(), BAD_TYPED_URL);
    }
    for title in [" ", "\u{202e}abc", "\n", &"🦀".repeat(257)] {
        let result = run(
            || panic!(),
            CancellationToken::new(),
            |form| {
                form.request.send(submit(URL, title, None)).unwrap();
            },
        );
        assert_eq!(result.unwrap_err(), BAD_TITLE);
    }
    let typed = submit(URL, "", None);
    assert!(confirm(
        &Subject::Link {
            title: "旧".into(),
            url: "https://other.test".into()
        },
        &typed
    )
    .is_err());
    assert!(confirm(&Subject::Files(vec![]), &typed).is_err());
    assert!(confirm(&Subject::TypedLink, &save(None)).is_err());
    assert!(confirm(
        &Subject::TypedLink,
        &Decision::SaveFiles { parent_id: None }
    )
    .is_err());
}

#[test]
fn cancellation_during_startup_stale_folders_and_missing_receipts_do_not_trigger_retries() {
    let store = Fixture {
        moved: true,
        lost: true,
        ..Fixture::default()
    };
    let cancel = CancellationToken::new();
    let send = |form: Prompt| form.request.send(submit(URL, "标题", None)).unwrap();
    assert_eq!(
        run(
            || {
                cancel.cancel();
                Ok(&store)
            },
            cancel.clone(),
            send
        )
        .unwrap(),
        CANCELLED
    );
    assert_eq!(
        run(
            || Ok(&store),
            CancellationToken::new(),
            |form| {
                form.request.send(Decision::LoadFolders).unwrap();
                let _ = form.folders.recv().unwrap().unwrap();
                form.request
                    .send(submit(URL, "标题", Some("chosen")))
                    .unwrap();
            }
        )
        .unwrap_err(),
        CHANGED
    );
    assert!(store.writes.borrow().is_empty());
    assert_eq!(
        run(|| Ok(&store), CancellationToken::new(), send).unwrap_err(),
        "未确认"
    );
    assert_eq!(store.writes.borrow().len(), 1);
}
