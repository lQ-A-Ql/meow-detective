use domain::{DataSourceId, FileEntryId};
use evidence_access::file_service::with_catalog_walk;
use evidence_access::file_service::WalkReader;
use evidence_access::file_service::WalkSettings;
use evidence_core::{FileSystemReader, LogicalFsReader};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

#[test]
fn serial_and_parallel_walks_preserve_the_same_real_directory_metadata() {
    let root = tempfile::tempdir_in(workspace()).unwrap();
    std::fs::create_dir_all(root.path().join("evidence/etc/nested")).unwrap();
    for (name, content) in [
        ("hostname", "host"),
        ("report.PDF", "pdf"),
        ("etc/nested/config", "config"),
    ] {
        std::fs::write(root.path().join("evidence").join(name), content).unwrap();
    }
    let path = root.path().join("evidence");
    let reader = LogicalFsReader::open(&path, "evidence").unwrap();
    let source = DataSourceId("source".into());
    let cancel = AtomicBool::new(false);
    let run = |input| {
        with_catalog_walk(
            WalkSettings {
                source: &source,
                root: FileEntryId("root".into()),
                root_path: String::new(),
                workspace: root.path(),
                cancel: &cancel,
                deadline_unix_ms: None,
                progress: None,
            },
            input,
            |walker| {
                let mut rows = BTreeMap::new();
                while let Some(batch) = walker.next_batch()? {
                    for entry in batch {
                        rows.insert(
                            entry.path.clone(),
                            (entry.entry_type, entry.size, entry.ext, entry.unix_mode),
                        );
                    }
                }
                Ok(rows)
            },
        )
        .unwrap()
    };
    let serial = run(WalkReader::Borrowed(&reader));
    let parallel = run(WalkReader::Prepared {
        readers: (0..4)
            .map(|_| {
                Box::new(LogicalFsReader::open(&path, "evidence").unwrap())
                    as Box<dyn FileSystemReader + Send>
            })
            .collect(),
    });
    assert_eq!(serial.0, parallel.0);
    assert_eq!(serial.1.file_count, 3);
    assert_eq!(serial.1.dir_count, parallel.1.dir_count);
    assert_eq!(serial.1.total_size, parallel.1.total_size);
}

#[test]
fn cancelled_walk_rejects_prepared_directory_readers() {
    let root = tempfile::tempdir_in(workspace()).unwrap();
    let source = DataSourceId("source".into());
    let cancel = AtomicBool::new(true);
    let result = with_catalog_walk(
        WalkSettings {
            source: &source,
            root: FileEntryId("root".into()),
            root_path: String::new(),
            workspace: root.path(),
            cancel: &cancel,
            deadline_unix_ms: None,
            progress: None,
        },
        WalkReader::Prepared {
            readers: vec![Box::new(
                LogicalFsReader::open(root.path(), "evidence").unwrap(),
            )],
        },
        |walker| walker.next_batch(),
    );
    assert!(result.is_err());
}

fn workspace() -> std::path::PathBuf {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/catalog-walk-tests");
    std::fs::create_dir_all(&directory).unwrap();
    directory
}
