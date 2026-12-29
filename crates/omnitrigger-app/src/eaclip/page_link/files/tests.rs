use super::*;
use crate::selection_actions::synthetic_menu_selection as selected;

#[test]
fn shell_snapshot_must_match_before_and_after_host_connection() {
    let a = r"D:\资料\半角;分号.txt";
    let b = r"D:\资料\文件夹";
    for invalid in [
        None,
        Some(selected(None, &[], true)),
        Some(selected(None, &[r"\\server\share\a"], false)),
    ] {
        let mut first = Some(invalid);
        assert!(capture_with::<()>(
            || Ok(first.take().unwrap()),
            || panic!("无效选区不启动宿主")
        )
        .is_err());
    }
    for second in [
        None,
        Some(selected(None, &[a, b], true)),
        Some(selected(None, &[a, b], false)),
        Some(selected(Some("other"), &[a, b], false)),
        Some(selected(Some("same"), &[b, a], false)),
        Some(selected(Some("same"), &[a], false)),
    ] {
        let mut values = [Some(selected(Some("same"), &[a, b], false)), second].into_iter();
        assert_eq!(
            capture_with(|| Ok(values.next().unwrap()), || Ok(())).unwrap_err(),
            SELECTION_CHANGED
        );
    }
    for desktop in [true, false] {
        let (_, paths) =
            capture_with(|| Ok(Some(selected(None, &[a, b], desktop))), || Ok(())).unwrap();
        assert_eq!(paths, [a, b]);
    }
}

#[test]
fn rejects_partial_ambiguous_or_nonlocal_batches_without_echoing_paths() {
    let file = r"D:\PRIVATE\file.txt";
    for bad in [
        "",
        r"D:\",
        r"D:\private\FILE.txt",
        "D:\\PRIVATE\\foo ",
        "D:\\PRIVATE\\x\u{202e}txt",
        r"\\server\share\file",
        r"C:/local/test",
        r"C:\nul.txt",
        r"D:\..\test",
        r"D:\a\file:extra",
        r"D:\OneDrive - Test\f",
        r"D:\dropbox\a",
        r"D:\iCloudDrive\b",
    ] {
        let err = validate_paths(&[file.into(), bad.into()]).unwrap_err();
        assert_eq!(err, INVALID);
    }
    let mut paths: Vec<_> = (0..32).map(|i| format!(r"D:\文件\{i} 🦀.txt")).collect();
    validate_paths(&paths).unwrap();
    paths.push(file.into());
    assert_eq!(validate_paths(&paths).unwrap_err(), INVALID);
    assert!(validate_paths(&[format!("D:\\{}", "x".repeat(1022))]).is_err());
    assert!(validate_paths(
        &(0..10)
            .map(|i| format!("D:\\{i}{}", "x".repeat(900)))
            .collect::<Vec<_>>()
    )
    .is_err());
}

#[cfg(windows)]
mod review_tests {
    use super::*;
    use crate::eaclip::page_link::{
        review, Decision, Folder, Link, Prompt, Store, Subject, CANCELLED, CHANGED, CLOSED, EXPIRED,
    };
    use std::{
        cell::Cell,
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[derive(Default)]
    struct LocalStore {
        paths: Vec<String>,
        writes: Cell<usize>,
        loads: Cell<usize>,
        moved: bool,
        parent: Option<String>,
    }

    impl Store for LocalStore {
        fn folders(&self) -> Result<Vec<Folder>, String> {
            self.loads.set(self.loads.get() + 1);
            Ok(vec![Folder {
                id: "chosen".into(),
                label: if self.moved && self.loads.get() > 1 {
                    "新名称"
                } else {
                    "位置"
                }
                .into(),
            }])
        }
        fn add(&self, _: Link<'_>) -> Result<(), String> {
            panic!("文件不能提交到链接接口")
        }
        fn add_files(
            &self,
            paths: &[String],
            directories: &[bool],
            folder: Option<&Folder>,
        ) -> Result<(), String> {
            assert_eq!(paths, self.paths);
            assert_eq!(directories, [false, true]);
            assert_eq!(folder.map(|f| f.id.as_str()), self.parent.as_deref());
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }
    }

    fn simulate(
        store: &LocalStore,
        act: impl FnOnce(Prompt) + Send,
    ) -> Result<&'static str, String> {
        let (tx, rx) = mpsc::channel::<Prompt>();
        let paths = store.paths.clone();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let prompt = rx.recv_timeout(Duration::from_secs(3)).unwrap();
                assert_eq!(prompt.subject, Subject::Files(paths));
                act(prompt);
            });
            review(
                store,
                Subject::Files(store.paths.clone()),
                tx,
                CancellationToken::new(),
                Instant::now() + Duration::from_secs(4),
            )
        })
    }

    #[test]
    fn only_explicit_file_confirmation_writes_original_paths_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("selected;sample.txt");
        std::fs::write(&file, []).unwrap();
        let mut store = LocalStore {
            paths: vec![
                file.to_str().unwrap().into(),
                dir.path().to_str().unwrap().into(),
            ],
            ..Default::default()
        };
        let save = |parent_id| Decision::SaveFiles { parent_id };
        assert_eq!(simulate(&store, drop).unwrap_err(), CLOSED);
        assert_eq!(
            simulate(&store, |p| p.request.send(Decision::Cancel).unwrap()).unwrap(),
            CANCELLED
        );
        assert!(simulate(&store, |p| p
            .request
            .send(Decision::Save {
                title: "错用".into(),
                parent_id: None
            })
            .unwrap())
        .is_err());
        assert_eq!(
            simulate(&store, |p| p
                .request
                .send(save(Some("chosen".into())))
                .unwrap())
            .unwrap_err(),
            CHANGED
        );
        let (tx, _rx) = mpsc::channel();
        assert_eq!(
            review(
                &store,
                Subject::Files(store.paths.clone()),
                tx,
                CancellationToken::new(),
                Instant::now()
            )
            .unwrap_err(),
            EXPIRED
        );
        assert_eq!((store.loads.get(), store.writes.get()), (0, 0));
        assert_eq!(
            simulate(&store, |p| {
                p.request.send(save(None)).unwrap();
                let _ = p.request.send(save(None));
            })
            .unwrap(),
            SAVED
        );
        assert_eq!((store.loads.get(), store.writes.get()), (0, 1));
        let choose = |p: Prompt| {
            p.request.send(Decision::LoadFolders).unwrap();
            let folder = p.folders.recv().unwrap().unwrap().remove(0);
            p.request.send(save(Some(folder.id))).unwrap();
        };
        store.parent = Some("chosen".into());
        assert_eq!(simulate(&store, choose).unwrap(), SAVED);
        assert_eq!((store.loads.get(), store.writes.get()), (2, 2));
        store.loads.set(0);
        store.moved = true;
        assert_eq!(simulate(&store, choose).unwrap_err(), CHANGED);
        std::fs::remove_file(file).unwrap();
        let (tx, rx) = mpsc::channel();
        assert_eq!(
            review(
                &store,
                Subject::Files(store.paths.clone()),
                tx,
                CancellationToken::new(),
                Instant::now() + Duration::from_secs(1)
            )
            .unwrap_err(),
            UNAVAILABLE
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(store.writes.get(), 2);
    }
}
