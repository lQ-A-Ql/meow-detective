use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use domain::{DataSourceId, FileEntryId};
use evidence_mount::{MountAccess, MountPath, MountReadPolicy};
use persistence_source::repositories::FileRepo;
use persistence_source::SourceReadSession;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseReadSession;

use super::{MountRegistry, MountRegistryError};
use crate::mount_backend::MountBackendError;

#[path = "mount_registry/live.rs"]
mod live;

const CASE_ROOT_ENV: &str = "FORENSICS_MOUNT_CASE_ROOT";
const DATA_SOURCE_ID_ENV: &str = "FORENSICS_MOUNT_DATA_SOURCE_ID";
const PARTITION_INDEX_ENV: &str = "FORENSICS_MOUNT_PARTITION_INDEX";
const MOUNT_POINT_ENV: &str = "FORENSICS_MOUNT_POINT";

#[test]
fn invalid_mount_points_are_validation_errors() {
    use domain::error::ServiceErrorCategory;

    let error = MountRegistryError::Backend(MountBackendError::InvalidMountPoint(
        "drive is occupied".to_string(),
    ));
    assert!(matches!(
        error.category(),
        domain::error::ErrorCategory::Validation
    ));
}

#[test]
#[ignore = "requires an imported E01 case and the Dokan runtime"]
fn real_e01_mount_reads_through_a_read_only_drive_and_releases_it() {
    let case_root = PathBuf::from(required_env(CASE_ROOT_ENV));
    let data_source_id = DataSourceId(required_env(DATA_SOURCE_ID_ENV));
    let partition_index = required_env(PARTITION_INDEX_ENV)
        .parse::<usize>()
        .expect("mount partition index must be an unsigned integer");
    let requested_mount_point = std::env::var(MOUNT_POINT_ENV).ok();
    let mut case_conn =
        CaseReadSession::open(&case_root.join("app.db")).expect("case control database must open");
    let case_id = CaseRepo::new(&case_conn)
        .list_all()
        .expect("case rows must be readable")
        .into_iter()
        .next()
        .expect("case row must exist")
        .id;
    let source_db = source_db_path(&case_conn, &case_root, &data_source_id);
    let expected_root_entries =
        mountable_root_child_count(&source_db, &data_source_id, partition_index);
    let (dense_directory, expected_dense_entries) =
        mountable_dense_directory(&source_db, &data_source_id, partition_index);
    let relative_path = readable_file_path(&source_db, &data_source_id, partition_index);
    let mount_path = MountPath::parse(&relative_path).expect("catalog path must be mountable");
    let session = app_services::evidence::MountService::new(
        &mut case_conn,
        &case_root,
        &case_id,
    )
    .logical(&data_source_id, partition_index, MountReadPolicy::default())
    .expect("real E01 mount session must open");
    let (catalog_dense_entries, catalog_dense_elapsed) =
        enumerate_session_directory(&session, &dense_directory);
    eprintln!(
        "catalog_dense_directory={} entries={} elapsed={catalog_dense_elapsed:?}",
        dense_directory, catalog_dense_entries
    );
    assert_eq!(catalog_dense_entries, expected_dense_entries);
    let handle_id = session
        .open(&mount_path, MountAccess::ReadOnly)
        .expect("direct session file must open");
    let expected = session
        .read_at(handle_id, 0, 64 * 1024)
        .expect("direct session file must read");
    session.close(handle_id).expect("direct handle must close");

    let registry = MountRegistry::default();
    let status = registry
        .mount_session(session, requested_mount_point.as_deref(), &case_id.0)
        .expect("Dokan mount must start");
    let mounted_file = mounted_path(&status.target.mount_point, &relative_path);
    let mut actual = Vec::new();
    std::fs::File::open(&mounted_file)
        .expect("mounted file must open through the host filesystem")
        .take(expected.len() as u64)
        .read_to_end(&mut actual)
        .expect("mounted file must read through the host filesystem");
    assert_eq!(actual, expected);
    let enumeration_started = Instant::now();
    let actual_root_entries = std::fs::read_dir(format!("{}\\", status.target.mount_point))
        .expect("mounted root must enumerate")
        .try_fold(0usize, |count, entry| entry.map(|_| count + 1))
        .expect("mounted root entries must be readable");
    let enumeration_elapsed = enumeration_started.elapsed();
    eprintln!("mounted_root_entries={actual_root_entries} elapsed={enumeration_elapsed:?}");
    assert_eq!(actual_root_entries, expected_root_entries);
    if expected_root_entries >= 10_000 {
        assert!(
            enumeration_elapsed < Duration::from_secs(5),
            "large mounted directory exceeded the 5 second regression limit: {enumeration_elapsed:?}"
        );
    }
    let mounted_dense_directory = mounted_path(&status.target.mount_point, &dense_directory);
    let (actual_dense_entries, cold_dense_elapsed) = enumerate_directory(&mounted_dense_directory);
    let (warm_dense_entries, warm_dense_elapsed) = enumerate_directory(&mounted_dense_directory);
    eprintln!(
        "mounted_dense_directory={} entries={} cold={cold_dense_elapsed:?} warm={warm_dense_elapsed:?}",
        dense_directory, actual_dense_entries
    );
    assert_eq!(actual_dense_entries, expected_dense_entries);
    assert_eq!(warm_dense_entries, expected_dense_entries);
    if expected_dense_entries >= 10_000 {
        assert!(
            cold_dense_elapsed < Duration::from_secs(5),
            "large mounted directory exceeded the 5 second cold regression limit: {cold_dense_elapsed:?}"
        );
        assert!(
            warm_dense_elapsed < Duration::from_secs(2),
            "large mounted directory exceeded the 2 second warm regression limit: {warm_dense_elapsed:?}"
        );
    }
    assert!(std::fs::OpenOptions::new()
        .write(true)
        .open(&mounted_file)
        .is_err());

    registry
        .unmount(&status.target.mount_id)
        .expect("Dokan mount must stop");
    wait_until_released(&status.target.mount_point);
}

#[test]
#[ignore = "requires an imported E01 case and the Dokan runtime"]
fn real_e01_mount_streams_a_large_file_with_bounded_latency() {
    let case_root = PathBuf::from(required_env(CASE_ROOT_ENV));
    let data_source_id = DataSourceId(required_env(DATA_SOURCE_ID_ENV));
    let partition_index = required_env(PARTITION_INDEX_ENV)
        .parse::<usize>()
        .expect("mount partition index must be an unsigned integer");
    let requested_mount_point = std::env::var(MOUNT_POINT_ENV).ok();
    let mut case_conn =
        CaseReadSession::open(&case_root.join("app.db")).expect("case control database must open");
    let case_id = CaseRepo::new(&case_conn)
        .list_all()
        .expect("case rows must be readable")
        .into_iter()
        .next()
        .expect("case row must exist")
        .id;
    let source_db = source_db_path(&case_conn, &case_root, &data_source_id);
    let session = app_services::evidence::MountService::new(
        &mut case_conn,
        &case_root,
        &case_id,
    )
    .logical(&data_source_id, partition_index, MountReadPolicy::default())
    .expect("real E01 mount session must open");
    let (relative_path, expected_size) =
        readable_large_file_path(&source_db, &data_source_id, partition_index, &session);

    let registry = MountRegistry::default();
    let status = registry
        .mount_session(session, requested_mount_point.as_deref(), &case_id.0)
        .expect("Dokan mount must start");
    let mounted_file = mounted_path(&status.target.mount_point, &relative_path);
    let started = Instant::now();
    let copied = io::copy(
        &mut std::fs::File::open(&mounted_file).expect("mounted large file must open"),
        &mut io::sink(),
    )
    .expect("mounted large file must stream");
    let elapsed = started.elapsed();
    eprintln!("mounted_read_bytes={copied} elapsed={elapsed:?}");
    assert_eq!(copied, expected_size);
    assert!(
        elapsed < Duration::from_secs(30),
        "mounted {copied}-byte file exceeded the 30 second regression limit: {elapsed:?}"
    );

    registry
        .unmount(&status.target.mount_id)
        .expect("Dokan mount must stop");
    wait_until_released(&status.target.mount_point);
}

fn required_env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} must be set for the real mount test"))
}

fn source_db_path(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> PathBuf {
    persistence_source::control::registered_source_db_path(case_conn, case_root, data_source_id)
        .expect("source database path must exist")
}

fn readable_file_path(
    source_db: &Path,
    data_source_id: &DataSourceId,
    partition_index: usize,
) -> String {
    readable_file_candidates(source_db, data_source_id, partition_index, 1, 1_048_576)
        .into_iter()
        .map(|(path, _)| strip_partition_prefix(&path, partition_index))
        .find(|path| MountPath::parse(path).is_ok())
        .expect("partition must contain a small Windows-representable file")
}

fn readable_file_candidates(
    source_db: &Path,
    data_source_id: &DataSourceId,
    partition_index: usize,
    minimum_size: u64,
    maximum_size: u64,
) -> Vec<(String, u64)> {
    let connection =
        SourceReadSession::open_at_path(source_db).expect("source database must open read-only");
    let repo = FileRepo::new(&connection);
    let mut candidates = BTreeSet::new();
    repo.visit_all(Some(&data_source_id.0), |entry| {
        let Some(size) = entry.size else {
            return Ok(());
        };
        if entry.data_source_id == *data_source_id
            && !entry.is_directory()
            && !entry.encrypted
            && !entry.deleted
            && (minimum_size..=maximum_size).contains(&size)
            && repo.find_partition_index_by_id(&entry.id)? == Some(partition_index)
        {
            candidates.insert((size, entry.path, entry.id.0));
            if candidates.len() > 256 {
                let _ = candidates.pop_last();
            }
        }
        Ok(())
    })
    .expect("mount sample catalog must be readable");
    candidates
        .into_iter()
        .map(|(size, path, _)| (path, size))
        .collect()
}

fn mountable_root_child_count(
    source_db: &Path,
    data_source_id: &DataSourceId,
    partition_index: usize,
) -> usize {
    let connection =
        SourceReadSession::open_at_path(source_db).expect("source database must open read-only");
    let repo = FileRepo::new(&connection);
    let root = repo
        .find_root_for_partition(data_source_id, partition_index)
        .expect("partition roots must be readable")
        .expect("partition root must exist");
    repo.find_mount_children_for_partition(&root.id, data_source_id, partition_index)
        .expect("root children must be readable")
        .into_iter()
        .filter(|entry| MountPath::parse(&entry.name).is_ok())
        .count()
}

fn mountable_dense_directory(
    source_db: &Path,
    data_source_id: &DataSourceId,
    partition_index: usize,
) -> (String, usize) {
    let connection =
        SourceReadSession::open_at_path(source_db).expect("source database must open read-only");
    let repo = FileRepo::new(&connection);
    let mut candidates = BTreeSet::new();
    repo.visit_all(Some(&data_source_id.0), |entry| {
        if entry.data_source_id != *data_source_id
            || entry.parent_id.is_none()
            || !entry.is_directory()
            || repo.find_partition_index_by_id(&entry.id)? != Some(partition_index)
        {
            return Ok(());
        }
        let child_count = repo
            .find_children(&entry.id)?
            .into_iter()
            .filter(|child| !child.deleted)
            .count();
        if child_count > 0 {
            candidates.insert((Reverse(child_count), entry.id.0, entry.path));
            if candidates.len() > 32 {
                let _ = candidates.pop_last();
            }
        }
        Ok(())
    })
    .expect("dense directory candidates must be readable");

    for (_, parent_id, stored_path) in candidates {
        let path = strip_partition_prefix(&stored_path, partition_index);
        let Ok(parent_path) = MountPath::parse(&path) else {
            continue;
        };
        let count = repo
            .find_mount_children_for_partition(
                &FileEntryId(parent_id),
                data_source_id,
                partition_index,
            )
            .expect("dense directory children must be readable")
            .into_iter()
            .filter(|entry| {
                MountPath::parse(&format!("{}/{}", parent_path.as_str(), entry.name)).is_ok()
            })
            .count();
        if count > 0 {
            return (path, count);
        }
    }
    panic!("partition must contain a mountable non-root directory")
}

fn enumerate_directory(path: &Path) -> (usize, Duration) {
    let started = Instant::now();
    let count = std::fs::read_dir(path)
        .expect("mounted directory must enumerate")
        .try_fold(0usize, |count, entry| entry.map(|_| count + 1))
        .expect("mounted directory entries must be readable");
    (count, started.elapsed())
}

fn enumerate_session_directory(
    session: &evidence_mount::MountSession,
    relative_path: &str,
) -> (usize, Duration) {
    let path = MountPath::parse(relative_path).expect("catalog directory path must be mountable");
    let started = Instant::now();
    let mut cursor = None;
    let mut count = 0usize;
    loop {
        let page = session
            .read_directory(&path, cursor.as_deref(), 4096)
            .expect("catalog directory must enumerate");
        count = count.saturating_add(page.entries.len());
        let Some(next_cursor) = page.next_cursor else {
            break;
        };
        cursor = Some(next_cursor);
    }
    (count, started.elapsed())
}

fn readable_large_file_path(
    source_db: &Path,
    data_source_id: &DataSourceId,
    partition_index: usize,
    session: &evidence_mount::MountSession,
) -> (String, u64) {
    let candidates = readable_file_candidates(
        source_db,
        data_source_id,
        partition_index,
        8_388_608,
        67_108_864,
    );
    for candidate in candidates {
        let path = strip_partition_prefix(&candidate.0, partition_index);
        let Ok(mount_path) = MountPath::parse(&path) else {
            continue;
        };
        let Ok(handle_id) = session.open(&mount_path, MountAccess::ReadOnly) else {
            continue;
        };
        let readable = session
            .read_at(handle_id, 0, 4096)
            .is_ok_and(|bytes| !bytes.is_empty());
        let _ = session.close(handle_id);
        if readable {
            return (path, candidate.1);
        }
    }
    panic!("partition must contain a readable 8-64 MiB Windows-representable file")
}

fn strip_partition_prefix(path: &str, partition_index: usize) -> String {
    path.trim_start_matches('/')
        .strip_prefix(&format!("[P{partition_index}]/"))
        .unwrap_or(path.trim_start_matches('/'))
        .to_string()
}

fn mounted_path(mount_point: &str, relative_path: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}\\{}",
        mount_point,
        relative_path.replace('/', "\\")
    ))
}

fn wait_until_released(mount_point: &str) {
    let root = format!("{mount_point}\\");
    for _ in 0..50 {
        if !Path::new(&root).exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("mount point was not released: {mount_point}");
}
