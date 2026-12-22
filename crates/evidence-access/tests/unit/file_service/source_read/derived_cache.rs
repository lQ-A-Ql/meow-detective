use std::{
    io::{self, Cursor, Read},
    sync::{Arc, Mutex},
};

use evidence_core::{FileSystemDirectoryLocator, FileSystemFileLocator, FsNode};
use persistence_source::repositories::FilesystemLocatorRepo;

use super::*;
use persistence_source::test_fixtures::corrupt_directory_locator;
use persistence_source::test_fixtures::reject_locator_rewrites;
crate::native_source_test_support!();
use crate::file_service::filesystem_locators::{
    restore_directory_locators, restore_file_locators, RestoredFilesystemLocatorCounts,
};
use crate::file_service::source_read::cache_limits::MAX_RESOLVED_PATH_CACHE_ENTRIES;

const CATALOG_FINGERPRINT: &str =
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn derived_path_resolution_does_not_retry_resource_contention_or_read_errors() {
    let busy = source_kernel::resources::ResourceError::Busy.into_io();
    assert!(!path_miss(&busy));
    assert!(!path_miss(&io::ErrorKind::UnexpectedEof.into()));
    assert!(!path_miss(&io::ErrorKind::PermissionDenied.into()));
    assert!(path_miss(&io::ErrorKind::NotFound.into()));
    assert!(path_miss(&io::ErrorKind::NotADirectory.into()));
}

struct MutableLocatorFilesystem {
    directory_locators: Arc<Mutex<Vec<FileSystemDirectoryLocator>>>,
    file_locators: Arc<Mutex<Vec<FileSystemFileLocator>>>,
    reject_directory_seed: bool,
    reject_file_seed: bool,
}

impl FileSystemReader for MutableLocatorFilesystem {
    fn read_capabilities(&self) -> evidence_core::FileSystemReadCapabilities {
        evidence_core::FileSystemReadCapabilities {
            range: evidence_core::FileRangeMode::Unavailable,
            seek: evidence_core::FileSeekMode::Unavailable,
        }
    }

    fn root(&self) -> io::Result<FsNode> {
        Ok(evidence_core::filesystem::root_node())
    }

    fn list_children(&self, _path: &str) -> io::Result<Vec<FsNode>> {
        Ok(Vec::new())
    }

    fn open_file(&self, _path: &str) -> io::Result<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(Vec::new())))
    }

    fn directory_locators(&self) -> Vec<FileSystemDirectoryLocator> {
        self.directory_locators
            .lock()
            .expect("lock directory locators")
            .clone()
    }

    fn seed_directory_locators(&self, locators: &[FileSystemDirectoryLocator]) -> io::Result<()> {
        if self.reject_directory_seed {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "injected invalid directory locator",
            ));
        }
        *self
            .directory_locators
            .lock()
            .expect("lock directory locators") = locators.to_vec();
        Ok(())
    }

    fn file_locators(&self) -> Vec<FileSystemFileLocator> {
        self.file_locators
            .lock()
            .expect("lock file locators")
            .clone()
    }

    fn seed_file_locators(&self, locators: &[FileSystemFileLocator]) -> io::Result<()> {
        if self.reject_file_seed {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "injected invalid file locator",
            ));
        }
        *self.file_locators.lock().expect("lock file locators") = locators.to_vec();
        Ok(())
    }

    fn data_source_name(&self) -> &str {
        "locator-test"
    }
}

fn source_connection() -> test_support::NativeSourceFixture {
    test_support::NativeSourceFixture::new("source-1", "locator-case")
}

fn candidate() -> PreviewPartitionCandidate {
    PreviewPartitionCandidate {
        partition_index: 2,
        filesystem_kind: crate::datasource_service::ImageFilesystemKind::Xfs,
        length: None,
        offset: 4096,
        lvm_identity: None,
    }
}

fn locator_scope() -> String {
    derived_filesystem_locator_scope(CATALOG_FINGERPRINT, &candidate())
        .expect("build locator scope")
}

#[test]
fn resolved_path_cache_is_bounded_for_large_analysis_scans() {
    let mut cache = DerivedSourceReadCache::default();
    for index in 0..=MAX_RESOLVED_PATH_CACHE_ENTRIES {
        cache.cache_resolved_path(
            format!("file-{index}"),
            ResolvedFilePath {
                filesystem_key: "xfs".to_string(),
                path: format!("var/www/{index}.php"),
            },
        );
    }

    assert_eq!(cache.resolved_paths.len(), MAX_RESOLVED_PATH_CACHE_ENTRIES);
    assert!(!cache.resolved_paths.contains_key("file-0"));
    assert!(cache
        .resolved_paths
        .contains_key(&format!("file-{MAX_RESOLVED_PATH_CACHE_ENTRIES}")));
}

#[test]
fn invalid_persisted_locator_payload_falls_back_without_seeding() {
    let fixture = source_connection();
    let connection = &fixture.connection;
    let source_id = domain::DataSourceId("source-1".to_string());
    let locator_scope = locator_scope();
    corrupt_directory_locator(connection, &source_id, 2, "xfs", &locator_scope)
        .expect("insert corrupt locator payload");
    let filesystem = MutableLocatorFilesystem {
        directory_locators: Arc::new(Mutex::new(Vec::new())),
        file_locators: Arc::new(Mutex::new(Vec::new())),
        reject_directory_seed: false,
        reject_file_seed: false,
    };

    assert_eq!(
        restore_directory_locators(
            &connection,
            &source_id,
            &candidate(),
            &locator_scope,
            &filesystem,
        ),
        0
    );
    assert!(filesystem
        .directory_locators
        .lock()
        .expect("lock directory locators")
        .is_empty());
}

#[test]
fn locator_flush_persists_only_when_discovery_count_increases() {
    let fixture = source_connection();
    let connection = &fixture.connection;
    let source_id = domain::DataSourceId("source-1".to_string());
    let filesystem_key = "xfs-root".to_string();
    let locator_scope = locator_scope();
    let directory_locators = Arc::new(Mutex::new(vec![
        FileSystemDirectoryLocator {
            path: "etc".to_string(),
            locator: "128".to_string(),
        },
        FileSystemDirectoryLocator {
            path: "var/www".to_string(),
            locator: "256".to_string(),
        },
    ]));
    let file_locators = Arc::new(Mutex::new(vec![
        FileSystemFileLocator {
            path: "etc/hosts".to_string(),
            locator: "129".to_string(),
        },
        FileSystemFileLocator {
            path: "var/www/index.html".to_string(),
            locator: "257".to_string(),
        },
    ]));
    let mut cache = DerivedSourceReadCache::default();
    cache.filesystems.insert(
        filesystem_key.clone(),
        Box::new(MutableLocatorFilesystem {
            directory_locators,
            file_locators,
            reject_directory_seed: false,
            reject_file_seed: false,
        }),
    );
    cache
        .filesystem_candidates
        .insert(filesystem_key.clone(), candidate());
    cache
        .filesystem_locator_scopes
        .insert(filesystem_key.clone(), locator_scope.clone());
    cache
        .persisted_locator_counts
        .insert(filesystem_key, RestoredFilesystemLocatorCounts::default());

    cache
        .flush_filesystem_locators(&connection, &source_id)
        .expect("persist discovered locators");
    assert_eq!(
        FilesystemLocatorRepo::new(&connection)
            .list_directory_locators(&source_id.0, 2, "xfs", &locator_scope)
            .expect("load persisted locators")
            .len(),
        2
    );
    assert_eq!(
        FilesystemLocatorRepo::new(&connection)
            .list_file_locators(&source_id.0, 2, "xfs", &locator_scope)
            .expect("load persisted file locators")
            .len(),
        2
    );

    reject_locator_rewrites(connection).expect("install locator rewrite guard");
    cache
        .flush_filesystem_locators(&connection, &source_id)
        .expect("unchanged locators should not be rewritten");
}

#[test]
fn rejected_locator_seed_is_not_marked_as_persisted() {
    let fixture = source_connection();
    let connection = &fixture.connection;
    let source_id = domain::DataSourceId("source-1".to_string());
    let locator_scope = locator_scope();
    FilesystemLocatorRepo::new(&connection)
        .replace_directory_locators(
            &source_id.0,
            2,
            "xfs",
            &locator_scope,
            &[
                persistence_source::repositories::FilesystemDirectoryLocatorRecord {
                    path: "etc".to_string(),
                    locator: "128".to_string(),
                },
            ],
        )
        .expect("persist locator");
    let filesystem = MutableLocatorFilesystem {
        directory_locators: Arc::new(Mutex::new(Vec::new())),
        file_locators: Arc::new(Mutex::new(Vec::new())),
        reject_directory_seed: true,
        reject_file_seed: false,
    };

    assert_eq!(
        restore_directory_locators(
            &connection,
            &source_id,
            &candidate(),
            &locator_scope,
            &filesystem,
        ),
        0
    );
}

#[test]
fn rejected_file_locator_seed_is_not_marked_as_persisted() {
    let fixture = source_connection();
    let connection = &fixture.connection;
    let source_id = domain::DataSourceId("source-1".to_string());
    let locator_scope = locator_scope();
    FilesystemLocatorRepo::new(&connection)
        .replace_file_locators(
            &source_id.0,
            2,
            "xfs",
            &locator_scope,
            &[
                persistence_source::repositories::FilesystemFileLocatorRecord {
                    path: "etc/hosts".to_string(),
                    locator: "129".to_string(),
                },
            ],
        )
        .expect("persist file locator");
    let filesystem = MutableLocatorFilesystem {
        directory_locators: Arc::new(Mutex::new(Vec::new())),
        file_locators: Arc::new(Mutex::new(Vec::new())),
        reject_directory_seed: false,
        reject_file_seed: true,
    };

    assert_eq!(
        restore_file_locators(
            &connection,
            &source_id,
            &candidate(),
            &locator_scope,
            &filesystem,
        ),
        0
    );
}
