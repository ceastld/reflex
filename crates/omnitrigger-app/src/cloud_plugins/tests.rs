use super::{api::Download, *};
use crate::action_packages;
use omnitrigger_actions::PackageCatalog;
use std::{fs, path::PathBuf};

struct Fixture {
    _dir: tempfile::TempDir,
    config: PathBuf,
    dest: PathBuf,
    plugin: Plugin,
}

fn download(plugin: &Plugin) -> Download {
    let compiled = format!("throw Error('安装时不应执行代码 v{}')", plugin.version);
    Download {
        plugin: plugin.clone(),
        source: compiled.clone(),
        sha256: format!("{:x}", Sha256::digest(&compiled)),
        compiled,
    }
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bindings.json");
        let plugin = Plugin {
            id: Uuid::new_v4(),
            title: "计分板".into(),
            version: 1,
            updated_at: 100,
            installed: None,
            local_issue: None,
        };
        let dest = action_packages::root(&config).join(format!("cloud-{}", plugin.id));
        Self {
            _dir: dir,
            config,
            dest,
            plugin,
        }
    }

    fn install(&self) -> Result<(), String> {
        package::install(&self.config, &self.plugin, &download(&self.plugin))
    }

    fn verify(&self) -> Result<(), String> {
        let catalog = PackageCatalog::load(&action_packages::root(&self.config));
        verify(&self.config, &self.plugin, &catalog)
    }

    fn refresh(&mut self) {
        self.plugin = package::with_status(&self.config, vec![self.plugin.clone()])
            .pop()
            .unwrap();
    }
}

#[test]
fn profile_credentials_are_distinct_from_sync_and_each_other() {
    let one = Fixture::new();
    let two = Fixture::new();
    let first = key(&one.config).unwrap();
    assert!(first.starts_with("OmniTrigger.CloudPlugins/"));
    assert_ne!(first, key(&two.config).unwrap());
    assert!(!first.contains(one.config.to_string_lossy().as_ref()));
}

#[test]
fn install_and_upgrade_keep_existing_action_bindings() {
    let mut example = Fixture::new();
    let call = example.plugin.call();
    example.install().unwrap();
    example.refresh();
    assert_eq!(example.plugin.installed, Some(1));
    assert!(example.plugin.local_issue.is_none());
    example.verify().unwrap();
    let saved = fs::read(example.dest.join("call.json")).unwrap();
    assert_eq!(serde_json::from_slice::<ActionCall>(&saved).unwrap(), call);
    example.plugin.title = "记分板升级版".into();
    example.plugin.version = 2;
    example.install().unwrap();
    assert!(example.verify().is_err());
    example.refresh();
    assert_eq!(example.plugin.installed, Some(2));
    let catalog = PackageCatalog::load(&action_packages::root(&example.config));
    assert!(catalog.diagnostics.is_empty());
    let loaded = catalog.resolve(&call).unwrap();
    assert_eq!(loaded.definition.title, "记分板升级版");
    assert_eq!(loaded.definition.runtime, "node");
    assert!(loaded.definition.single_instance);
    assert!(fs::read_to_string(loaded.entry_path)
        .unwrap()
        .contains("v2"));
    example.plugin.version = 1;
    assert!(example.install().is_err());
    assert!(!example.config.exists());
}

#[test]
fn local_edits_and_unmanaged_files_are_never_overwritten() {
    let mut example = Fixture::new();
    example.install().unwrap();
    example.refresh();
    example.plugin.version = 2;
    for name in [
        "main.jsx",
        "main.mjs",
        "action.json",
        "call.json",
        "cloud.json",
        "个人笔记.md",
    ] {
        let path = example.dest.join(name);
        let original = fs::read(&path).ok();
        fs::write(&path, "本机更改").unwrap();
        assert!(example.verify().is_err());
        assert!(example.install().is_err());
        example.refresh();
        assert!(example.plugin.local_issue.is_some());
        assert_eq!(example.plugin.installed, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), "本机更改");
        if let Some(original) = original {
            fs::write(&path, original).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        example.refresh();
        assert!(example.plugin.local_issue.is_none());
        assert_eq!(example.plugin.installed, Some(1));
    }
    example.install().unwrap();
}

#[test]
fn conflicting_catalog_rolls_back_and_index_guard_blocks_parallel_writes() {
    let mut example = Fixture::new();
    let guard = crate::legacy_upgrade::IndexGuard::acquire(&example.config).unwrap();
    assert!(example.install().is_err());
    assert!(!example.dest.exists());
    drop(guard);
    example.install().unwrap();
    example.refresh();
    let duplicate = action_packages::root(&example.config).join("other");
    fs::create_dir(&duplicate).unwrap();
    fs::copy(
        example.dest.join("action.json"),
        duplicate.join("action.json"),
    )
    .unwrap();
    example.plugin.version = 2;
    assert!(example.install().is_err());
    assert!(fs::read_to_string(example.dest.join("main.mjs"))
        .unwrap()
        .contains("v1"));
    example.refresh();
    assert!(example.plugin.local_issue.is_some());
    assert!(example.plugin.installed.is_none());
    fs::remove_file(duplicate.join("action.json")).unwrap();
    fs::remove_dir(duplicate).unwrap();
    example.refresh();
    example.verify().unwrap();
}

#[test]
fn same_id_in_another_directory_cannot_substitute_for_cloud_package() {
    let mut example = Fixture::new();
    example.install().unwrap();
    example.refresh();
    let other = example.dest.with_file_name("other");
    fs::rename(&example.dest, &other).unwrap();
    assert!(example.verify().is_err());
    example.refresh();
    assert!(example.plugin.local_issue.is_some());
    assert!(example.plugin.installed.is_none());
    assert!(example.install().is_err());
    assert!(!example.dest.exists());
    assert!(other.join("main.mjs").is_file());
}

#[test]
fn copying_profile_blocks_writes_to_only_that_profile() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut one = Fixture::new();
    let two = Fixture::new();
    one.install().unwrap();
    one.refresh();
    one.plugin.version = 2;
    let lock = one.config.with_file_name(crate::legacy_upgrade::INDEX_LOCK);
    let profile_reader = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(lock)
        .unwrap();
    assert!(one.install().is_err());
    two.install().unwrap();
    drop(profile_reader);
    one.install().unwrap();
}

#[test]
fn avoids_cloud_folders_and_existing_unmanaged_directories() {
    let mut example = Fixture::new();
    let cloud = example
        .config
        .with_file_name("OneDrive")
        .join("config.json");
    let config = std::mem::replace(&mut example.config, cloud);
    assert!(example.install().is_err());
    assert!(!example.config.parent().unwrap().exists());
    example.config = config;
    fs::create_dir_all(&example.dest).unwrap();
    assert!(example.install().is_err());
    assert_eq!(fs::read_dir(&example.dest).unwrap().count(), 0);
}
