//! Real E01 catalog integrity regression tests.
//!
//! Each test runs the production filesystem enumeration into an isolated
//! source database, then validates the persisted catalog as a graph rather
//! than accepting only a non-empty file count. BitLocker samples additionally
//! validate runtime-bound analysis and deleted-recovery access.
//!
//! Run all four samples serially:
//!   $env:FORENSICS_WINDOWS1_E01_FIXTURE='...'
//!   $env:FORENSICS_WINDOWS2_E01_FIXTURE='...'
//!   $env:FORENSICS_LINUX1_E01_FIXTURE='...'
//!   $env:FORENSICS_LINUX2_E01_FIXTURE='...'
//!   cargo test -p app-services --test e01_catalog_integrity -- --ignored --nocapture --test-threads=1

use app_services::bitlocker_service::{
    BitLockerKeyStore, BitLockerKeyStoreError, BitLockerRuntimeContext,
};
use domain::{DataSourceId, DataSourcePlatform};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::datasource_service::{
    detect_image_filesystem, expand_lvm_pool_candidates, ImageFilesystemKind,
};
use evidence_access::file_service;
use evidence_access::file_service::PreviewRuntimeRegistry;
use image_e01::E01Reader;
use persistence_sqlite::repositories::DataSourceRepo;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use volume_bitlocker::{MetadataFingerprint, Passphrase, PersistedKeyBlob};

#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/catalog_generation.rs"]
mod catalog_generation;
#[path = "support/e01_catalog_integrity/extraction_benchmark.rs"]
mod extraction_benchmark;
#[path = "support/source_generation.rs"]
mod source_generation;

const WINDOWS1_ENV: &str = "FORENSICS_WINDOWS1_E01_FIXTURE";
const WINDOWS2_ENV: &str = "FORENSICS_WINDOWS2_E01_FIXTURE";
const LINUX1_ENV: &str = "FORENSICS_LINUX1_E01_FIXTURE";
const LINUX2_ENV: &str = "FORENSICS_LINUX2_E01_FIXTURE";
const WINDOWS1_RECOVERY_ENV: &str = "FORENSICS_BITLOCKER_PRIVATE_LIUYANG_RECOVERY_PASSWORD";
const WINDOWS2_RECOVERY_ENV: &str = "FORENSICS_BITLOCKER_PRIVATE_JC2_RECOVERY_PASSWORD";
const ENUMERATION_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct TestKeyStore {
    blobs: Mutex<HashMap<String, Vec<u8>>>,
}

impl BitLockerKeyStore for TestKeyStore {
    fn load(
        &self,
        fingerprint: &MetadataFingerprint,
    ) -> Result<Option<PersistedKeyBlob>, BitLockerKeyStoreError> {
        self.blobs
            .lock()
            .expect("test key store lock")
            .get(fingerprint.as_str())
            .cloned()
            .map(PersistedKeyBlob::from_storage)
            .transpose()
            .map_err(BitLockerKeyStoreError::CorruptBlob)
    }

    fn store(
        &self,
        fingerprint: &MetadataFingerprint,
        blob: PersistedKeyBlob,
    ) -> Result<(), BitLockerKeyStoreError> {
        self.blobs.lock().expect("test key store lock").insert(
            fingerprint.as_str().to_string(),
            blob.expose_for_storage().to_vec(),
        );
        Ok(())
    }

    fn delete(&self, fingerprint: &MetadataFingerprint) -> Result<bool, BitLockerKeyStoreError> {
        Ok(self
            .blobs
            .lock()
            .expect("test key store lock")
            .remove(fingerprint.as_str())
            .is_some())
    }
}

#[derive(Debug, Default)]
struct CatalogCounts {
    rows: u64,
    files: u64,
    directories: u64,
    roots: u64,
    root_children: u64,
    reachable: u64,
    orphans: u64,
    foreign_rows: u64,
    invalid_types: u64,
    empty_non_root_paths: u64,
    files_without_size: u64,
}

fn fixture_path(env_name: &str) -> PathBuf {
    std::env::var_os(env_name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {env_name} to run this ignored real E01 test"))
}

fn recovery_password_env(env_name: &str) -> Option<&'static str> {
    match env_name {
        WINDOWS1_ENV => Some(WINDOWS1_RECOVERY_ENV),
        WINDOWS2_ENV => Some(WINDOWS2_RECOVERY_ENV),
        _ => None,
    }
}

fn enumerate_staged_catalog(
    case_root: &Path,
    source_conn: &impl persistence_source::SourceWriteAccess,
    data_source_id: &DataSourceId,
    fixture: &Path,
    probe: &evidence_access::datasource_service::ImageFilesystemProbe,
    cancel_token: Arc<AtomicBool>,
    env_name: &str,
) -> persistence_sqlite::DbResult<(u64, u64, u64)> {
    use import_core::catalog::build_native_catalog;
    use import_core::catalog::CatalogInputPolicy;
    use import_core::catalog::NativeCatalogRequest;
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&case_root.join("app.db"))?;
    let case = persistence_source::repositories::DataSourceRepo::new(source_conn)
        .case_id(data_source_id)?;
    let source = DataSourceRepo::new(&connection)
        .find_by_case(&case)?
        .into_iter()
        .find(|source| source.id == *data_source_id)
        .expect("registered E01 catalog source");
    let platform = DataSourceRepo::new(&connection)
        .find_storage(data_source_id)?
        .expect("registered E01 storage")
        .platform
        .parse()
        .expect("registered E01 platform");
    let mut config =
        import_core::pipeline::ImportSourceConfig::from_registered(&source, platform, None)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    config.prepared_probe = Some(probe.clone());
    let job =
        persistence_sqlite::repositories::JobRepo::new(&connection).create(&case.0, env_name)?;
    let result = build_native_catalog(NativeCatalogRequest {
        connection: &mut connection,
        case_id: &case,
        case_root,
        source: &source,
        job_id: &job,
        import_config: config,
        input_policy: CatalogInputPolicy::Observe(
            domain::structure::AcquisitionId::new(format!("{env_name}:catalog")).unwrap(),
        ),
        cancel: &cancel_token,
        deadline_unix_ms: None,
        max_workers: Some(1),
        event_sink: None,
        profiler: None,
        validate_publication: None,
    })
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    assert_eq!(
        source.source_path.canonicalize().unwrap(),
        fixture.canonicalize().unwrap()
    );
    Ok((
        result.counts.files,
        result.counts.directories,
        result.counts.total_bytes,
    ))
}

fn run_catalog_integrity_test(env_name: &str, platform: DataSourcePlatform) {
    let fixture = fixture_path(env_name);
    assert!(
        fixture.is_file(),
        "{env_name} must point to an existing E01 file: {}",
        fixture.display()
    );

    let temp = TempDir::new().expect("create isolated catalog test root");
    let active = app_services::cases::create_case(
        &temp.path().join("cases"),
        "catalog-integrity",
        Some("catalog-integrity-test"),
    )
    .expect("create isolated catalog test case");
    let case_id = active.meta.id.clone();

    active
        .with_write::<_, persistence_sqlite::DbError>(|case_conn| {
            let mut probe_reader = E01Reader::open(&fixture)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let mut probe = detect_image_filesystem(&mut probe_reader)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            expand_lvm_pool_candidates(
                &mut probe,
                &fixture,
                &domain::DataSourceKind::E01,
            );
            let bitlocker_indices = probe
                .candidates
                .iter()
                .filter(|candidate| candidate.kind == ImageFilesystemKind::BitLocker)
                .map(|candidate| candidate.partition_index.unwrap_or_default() as u32)
                .collect::<Vec<_>>();

            let source = evidence_access::datasource_service::attach_data_source(
                case_conn,
                &case_id,
                env_name,
                &fixture,
                domain::DataSourceKind::E01,
                platform,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let source_conn = persistence_source::SourceWriteSession::open_or_create(&active.case_root, &source.id)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            persistence_source::repositories::DataSourceRepo::new(&source_conn)
                .upsert_source_local_metadata(&case_id, &source)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let cancel_token = Arc::new(AtomicBool::new(false));
            let completed = Arc::new(AtomicBool::new(false));
            let timeout_cancel = Arc::clone(&cancel_token);
            let timeout_completed = Arc::clone(&completed);
            let timeout_label = env_name.to_string();
            let timer = thread::spawn(move || {
                let started = Instant::now();
                while !timeout_completed.load(Ordering::Relaxed)
                    && started.elapsed() < ENUMERATION_TIMEOUT
                {
                    thread::sleep(Duration::from_millis(250));
                }
                if !timeout_completed.load(Ordering::Relaxed) {
                    timeout_cancel.store(true, Ordering::Relaxed);
                    eprintln!(
                        "{timeout_label}: enumeration timeout reached; cancellation requested"
                    );
                }
            });
            let enumeration_started = Instant::now();
            let stats = enumerate_staged_catalog(
                &active.case_root,
                &source_conn,
                &source.id,
                &fixture,
                &probe,
                Arc::clone(&cancel_token),
                env_name,
            )
            .map(|(files, directories, total_size)| {
                evidence_access::file_service::EnumerationStats {
                    file_count: files,
                    dir_count: directories,
                    total_size,
                    warnings: Vec::new(),
                    diagnostics: Vec::new(),
                }
            });
            completed.store(true, Ordering::Relaxed);
            timer.join().expect("enumeration timeout timer must exit");
            let stats = stats?;
            assert!(
                enumeration_started.elapsed() < ENUMERATION_TIMEOUT,
                "{env_name}: filesystem enumeration exceeded the 10 minute test threshold"
            );
            drop(source_conn);

            let bitlocker_runtime = Arc::new(BitLockerUnlockRegistry::default());
            let mut bitlocker_file_count = 0;
            let mut bitlocker_directory_count = 0;
            if !bitlocker_indices.is_empty() {
                let recovery_env = recovery_password_env(env_name).unwrap_or_else(|| {
                    panic!(
                        "{env_name}: BitLocker candidate detected but no recovery-password environment mapping exists"
                    )
                });
                let recovery_password = std::env::var(recovery_env).unwrap_or_else(|_| {
                    panic!(
                        "{env_name}: set {recovery_env} to test the complete BitLocker catalog"
                    )
                });
                let preview_runtime = Arc::new(PreviewRuntimeRegistry::default());
                let key_store = TestKeyStore::default();
                let runtimes = BitLockerRuntimeContext::new(
                    &preview_runtime,
                    &bitlocker_runtime,
                    &key_store,
                );
                for partition_index in bitlocker_indices.iter().copied() {
                    let revision = persistence_sqlite::repositories::SourceRevisionRepo::new(case_conn)
                        .current(&case_id.0, &source.id.0)?.0;
                    let volume = app_services::bitlocker_service::resolve_bitlocker_volume(
                        case_conn, &active.case_root, &revision, partition_index,
                    ).map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
                    let status = app_services::bitlocker_service::unlock_bitlocker_with_recovery_password(
                        case_conn,
                        &volume,
                        Passphrase::new(recovery_password.clone()),
                        runtimes,
                    )
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
                    assert!(
                        status.unlocked,
                        "{env_name}: BitLocker partition {partition_index} did not unlock"
                    );
                    let tasks = source_kernel::task_runtime::TaskManager::new();
                    let scheduled =
                        app_services::import::schedule_unlocked_catalog(
                            app_services::import::UnlockedCatalogImport {
                                connection: case_conn,
                                root: &active.case_root,
                                source_revision: &revision,
                                partition_index,
                                readers: runtimes,
                                capabilities: Arc::new(
                                    app_services::import::StructureRunCapabilityPort::with_bitlocker(
                                        preview_runtime.clone(),
                                        bitlocker_runtime.clone(),
                                    ),
                                ),
                                tasks: &tasks,
                            },
                        )
                        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
                    let catalog = app_services::import::finish_unlocked_catalog(
                        scheduled, &tasks,
                    )
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
                    assert!(
                        catalog.imported,
                        "{env_name}: BitLocker partition {partition_index} catalog was not imported"
                    );
                    bitlocker_file_count += catalog.file_count.unwrap_or_default();
                    bitlocker_directory_count += catalog.directory_count.unwrap_or_default();
                    eprintln!(
                        "{env_name}: BitLocker partition {partition_index} catalog files={} dirs={}",
                        catalog.file_count.unwrap_or_default(),
                        catalog.directory_count.unwrap_or_default()
                    );
                }
            }

            let source_conn = persistence_source::SourceWriteSession::open_or_create(&active.case_root, &source.id)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;

            let counts = read_catalog_counts(&source_conn, &source.id)?;
            assert_catalog_integrity(&counts, env_name, &source.id);
            if platform == DataSourcePlatform::Windows {
                assert_windows_root_names(&source_conn, &source.id, env_name)?;
            }
            assert_eq!(
                stats.file_count + bitlocker_file_count,
                counts.files,
                "{env_name}: enumeration file count differs from persisted source DB"
            );
            assert_eq!(
                stats.dir_count + bitlocker_directory_count,
                counts.directories,
                "{env_name}: enumeration directory count differs from persisted source DB"
            );

            eprintln!(
                "catalog integrity: sample={} source={} platform={} rows={} files={} dirs={} roots={} reachable={} orphans={}",
                env_name,
                source.id.0,
                platform,
                counts.rows,
                counts.files,
                counts.directories,
                counts.roots,
                counts.reachable,
                counts.orphans,
            );
            if extraction_benchmark::is_enabled() {
                extraction_benchmark::run(extraction_benchmark::Context {
                    case_conn,
                    case_root: &active.case_root,
                    case_id: &case_id,
                    data_source_id: &source.id,
                    source_conn: &source_conn,
                    bitlocker_runtime: &bitlocker_runtime,
                    env_name,
                })?;
                return Ok(());
            }
            assert_source_file_extraction(
                case_conn,
                &active.case_root,
                &case_id,
                &source.id,
                &source_conn,
                &bitlocker_runtime,
                env_name,
            )?;
            if !bitlocker_indices.is_empty() {
                assert_bitlocker_analysis_and_recovery(
                    case_conn,
                    &active.case_root,
                    &case_id,
                    &source.id,
                    &source_conn,
                    &bitlocker_indices,
                    &bitlocker_runtime,
                    env_name,
                )?;
            }
            Ok(())
        })
        .expect("catalog integrity test failed");
}

#[allow(clippy::too_many_arguments)]
fn assert_source_file_extraction(
    case_conn: &impl persistence_sqlite::CaseReadAccess,
    case_root: &Path,
    case_id: &domain::CaseId,
    data_source_id: &DataSourceId,
    source_conn: &impl persistence_source::SourceWriteAccess,
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    env_name: &str,
) -> persistence_sqlite::DbResult<()> {
    let candidates = persistence_source::test_fixtures::bounded_extraction_candidates(
        source_conn,
        data_source_id,
    )?;

    let export_root = TempDir::new()?;
    let mut failures = Vec::new();
    for (local_id, size) in candidates {
        let global_id = persistence_source::control::GlobalFileId::new(
            data_source_id.clone(),
            domain::FileEntryId(local_id),
        )
        .encode()
        .0;
        let preview_runtime = file_service::PreviewRuntimeRegistry::default();
        let file_ref =
            file_service::get_file_metadata_for_case(case_conn, case_root, case_id, &global_id)
                .expect("read preview reference")
                .evidence_ref;
        let session = match file_service::open_preview_session_for_case_with_bitlocker(
            bitlocker_runtime,
            &preview_runtime,
            case_conn,
            case_root,
            case_id,
            &file_ref,
        ) {
            Ok(session) => session,
            Err(error) => {
                failures.push(error.to_string());
                continue;
            }
        };
        let preview_request = domain::evidence_io::FileRangeRequest {
            handle_id: session.handle_id,
            offset: 0,
            length: size.min(4_096) as u32,
        };
        let preview = match file_service::read_bound_preview_session_range_for_case(
            &preview_runtime,
            case_id,
            &preview_request,
        ) {
            Ok(response) => response.range.raw_bytes,
            Err(error) => {
                failures.push(error.to_string());
                continue;
            }
        };
        if preview.is_empty() {
            continue;
        }

        let destination = export_root.path().join(format!("{}.bin", failures.len()));
        let extraction = match file_service::extract_file_to_destination_for_case_with_bitlocker(
            bitlocker_runtime,
            case_conn,
            case_root,
            case_id,
            &file_service::get_file_metadata_for_case(case_conn, case_root, case_id, &global_id)
                .expect("read export reference")
                .evidence_ref,
            &destination,
            false,
        ) {
            Ok(result) => result,
            Err(error) => {
                failures.push(error.to_string());
                continue;
            }
        };
        let exported = std::fs::read(&destination)?;
        assert_eq!(&exported[..preview.len()], preview.as_slice());
        assert_eq!(exported.len() as u64, size);
        assert_eq!(extraction.bytes_written, size);
        assert_eq!(extraction.source_size, Some(size));
        assert_eq!(extraction.sha256, hex::encode(Sha256::digest(&exported)));
        assert!(extraction.size_verified);
        eprintln!(
            "{env_name}: physical extraction file={global_id} bytes={size} sha256={}",
            extraction.sha256
        );
        return Ok(());
    }

    Err(persistence_sqlite::DbError::System(format!(
        "{env_name}: no bounded regular file could be previewed and physically extracted; first failures: {}",
        failures.into_iter().take(5).collect::<Vec<_>>().join(" | ")
    )))
}

#[allow(clippy::too_many_arguments)]
fn assert_bitlocker_analysis_and_recovery(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    case_id: &domain::CaseId,
    data_source_id: &DataSourceId,
    source_conn: &impl persistence_source::SourceWriteAccess,
    partition_indices: &[u32],
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    env_name: &str,
) -> persistence_sqlite::DbResult<()> {
    for partition_index in partition_indices.iter().copied() {
        let recovery_context =
            source_reconstruction::deleted_recovery::DeletedRecoveryContext::new(
                case_conn,
                case_root,
                case_id,
                data_source_id,
            )
            .with_bitlocker_runtime(Arc::clone(bitlocker_runtime));
        let recovery = recovery_context
            .run(Some(partition_index))
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        assert!(
            recovery.failures.is_empty(),
            "{env_name}: BitLocker partition {partition_index} recovery failures: {:?}",
            recovery.failures
        );
        assert_eq!(
            recovery.scans.len(),
            1,
            "{env_name}: BitLocker partition {partition_index} must produce one recovery scan"
        );
        assert_eq!(recovery.scans[0].filesystem_type, "ntfs");
        assert_bitlocker_recovery_content(
            case_conn,
            case_root,
            case_id,
            data_source_id,
            partition_index,
            &recovery_context,
            env_name,
        )?;
    }

    let analysis_partition = partition_indices[0];
    catalog_generation::prepare_update(source_conn);
    persistence_source::test_fixtures::retain_catalog_partition(
        source_conn,
        data_source_id,
        analysis_partition,
    )?;
    source_generation::seal(source_conn, data_source_id);
    let locked_runtime = analysis_core::analysis_service::AnalysisSourceReadRuntime::default();
    let locked = analysis_core::analysis_service::get_file_classification_board(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        64,
        &locked_runtime,
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    assert!(
        locked
            .warnings
            .iter()
            .any(|warning| warning.contains("BitLocker volume is locked")),
        "{env_name}: analysis without the verified runtime must reject BitLocker content"
    );

    let runtime =
        analysis_core::analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
            Arc::clone(bitlocker_runtime),
        );
    let unlocked = analysis_core::analysis_service::get_file_classification_board(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        64,
        &runtime,
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    assert!(unlocked.total_files > 0);
    assert!(
        unlocked
            .warnings
            .iter()
            .all(|warning| !warning.contains("BitLocker volume is locked")),
        "{env_name}: verified BitLocker runtime was not applied to analysis reads"
    );
    assert_bitlocker_extraction(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        source_conn,
        &runtime,
        env_name,
    )?;
    eprintln!(
        "{env_name}: BitLocker analysis files={} magic={} recoveryPartitions={}",
        unlocked.total_files,
        unlocked.magic_classified_count,
        partition_indices.len()
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn assert_bitlocker_recovery_content(
    case_conn: &impl persistence_sqlite::CaseReadAccess,
    case_root: &Path,
    case_id: &domain::CaseId,
    data_source_id: &DataSourceId,
    partition_index: u32,
    context: &source_reconstruction::deleted_recovery::DeletedRecoveryContext<'_>,
    env_name: &str,
) -> persistence_sqlite::DbResult<()> {
    let page = source_reconstruction::deleted_recovery::list_deleted_recoveries(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        partition_index,
        0,
        1_000,
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let candidate = page.recoveries.iter().find(|candidate| {
        candidate.entry_type.as_deref() == Some("file")
            && candidate.completeness == domain::deleted_recovery::RecoveryCompleteness::Complete
            && candidate.declared_size > 0
            && candidate.declared_size <= 16 * 1024 * 1024
    });
    let Some(candidate) = candidate else {
        eprintln!(
            "{env_name}: BitLocker partition {partition_index} has no bounded complete deleted-file content oracle"
        );
        return Ok(());
    };

    let read_length = u32::try_from(candidate.declared_size.min(4_096)).unwrap_or(4_096);
    let content = context
        .read_range(&candidate.id, 0, read_length)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    assert_eq!(content.bytes_read, read_length);
    assert!(!content.verified_range_ordinals.is_empty());

    let export_path = case_root
        .join("bitlocker-recovery-regression")
        .join(format!("partition-{partition_index}-recovery.bin"));
    let exported = context
        .export(&candidate.id, &export_path, false)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    assert_eq!(exported.bytes_written, candidate.declared_size);
    assert_eq!(
        candidate.content_sha256.as_deref(),
        Some(exported.sha256.as_str())
    );
    assert_eq!(
        std::fs::metadata(&export_path)?.len(),
        candidate.declared_size,
        "{env_name}: exported deleted file length differs from the verified recovery record"
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn assert_bitlocker_extraction(
    case_conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    case_id: &domain::CaseId,
    data_source_id: &DataSourceId,
    source_conn: &impl persistence_source::SourceWriteAccess,
    runtime: &analysis_core::analysis_service::AnalysisSourceReadRuntime,
    env_name: &str,
) -> persistence_sqlite::DbResult<()> {
    let categories = ["Registry", "BrowserHistory", "Email", "EventLogs"];
    let selected = categories
        .iter()
        .filter_map(|category| {
            analysis_core::analysis_service::evidence_candidates_for_categories(
                source_conn,
                &[*category],
            )
            .ok()
            .filter(|candidates| !candidates.is_empty())
            .map(|candidates| (*category, candidates.len()))
        })
        .min_by_key(|(_, count)| *count);
    let Some((category, candidate_count)) = selected else {
        eprintln!("{env_name}: BitLocker catalog has no structured Windows artifact candidate");
        return Ok(());
    };

    let locked_runtime = analysis_core::analysis_service::AnalysisSourceReadRuntime::default();
    let locked_run_id = format!("{env_name}-bitlocker-locked");
    let mut prepared =
        bound_analysis::PreparedAnalysis::new(case_conn, case_root, case_id, data_source_id)
            .unwrap();
    let baseline = prepared.baseline().unwrap();
    let locked = analysis_core::analysis_service::run_bound_analysis(
        &mut prepared.input().unwrap(),
        analysis_core::analysis_service::AnalysisRequest {
            baseline: &baseline,
            categories: &[category],
            runtime: &locked_runtime,
            cancel: Arc::new(AtomicBool::new(false)),
            run_id: &locked_run_id,
            browser_password: None,
        },
        |_| {},
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let locked = locked.dto;
    assert!(
        locked
            .warnings
            .iter()
            .any(|warning| warning.contains("BitLocker volume is locked")),
        "{env_name}: locked extraction did not report the missing BitLocker runtime"
    );

    drop(prepared);
    let unlocked_run_id = format!("{env_name}-bitlocker-unlocked");
    let mut prepared =
        bound_analysis::PreparedAnalysis::new(case_conn, case_root, case_id, data_source_id)
            .unwrap();
    let baseline = prepared.baseline().unwrap();
    let unlocked = analysis_core::analysis_service::run_bound_analysis(
        &mut prepared.input().unwrap(),
        analysis_core::analysis_service::AnalysisRequest {
            baseline: &baseline,
            categories: &[category],
            runtime,
            cancel: Arc::new(AtomicBool::new(false)),
            run_id: &unlocked_run_id,
            browser_password: None,
        },
        |_| {},
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let unlocked = unlocked.dto;
    assert!(unlocked.scanned_count > 0);
    assert_eq!(
        unlocked.checkpoint_hit_count, 0,
        "{env_name}: locked source reads must not create extraction checkpoints"
    );
    assert!(
        unlocked
            .warnings
            .iter()
            .all(|warning| !warning.contains("BitLocker volume is locked")),
        "{env_name}: unlocked extraction still attempted ciphertext reads"
    );
    eprintln!(
        "{env_name}: BitLocker extraction category={category} candidates={candidate_count} scanned={} artifacts={}",
        unlocked.scanned_count, unlocked.artifact_count
    );
    Ok(())
}

fn read_catalog_counts(
    conn: &impl persistence_source::SourceReadAccess,
    data_source_id: &DataSourceId,
) -> persistence_sqlite::DbResult<CatalogCounts> {
    let counts = persistence_source::test_fixtures::catalog_counts(conn, data_source_id)?;
    Ok(CatalogCounts {
        rows: counts.rows,
        files: counts.files,
        directories: counts.directories,
        roots: counts.roots,
        root_children: counts.root_children,
        reachable: counts.reachable,
        orphans: counts.orphans,
        foreign_rows: counts.foreign_rows,
        invalid_types: counts.invalid_types,
        empty_non_root_paths: counts.empty_non_root_paths,
        files_without_size: counts.files_without_size,
    })
}

fn assert_windows_root_names(
    conn: &impl persistence_source::SourceReadAccess,
    data_source_id: &DataSourceId,
    env_name: &str,
) -> persistence_sqlite::DbResult<()> {
    let root_child_count = |name: &str| {
        persistence_source::test_fixtures::root_child_name_count(conn, data_source_id, name)
    };
    for expected in [
        "Program Files",
        "Program Files (x86)",
        "System Volume Information",
    ] {
        assert!(
            root_child_count(expected)? > 0,
            "{env_name}: imported catalog has no root child named {expected:?}"
        );
    }
    for alias in ["PROGRA~1", "PROGRA~2", "SYSTEM~1"] {
        assert_eq!(
            root_child_count(alias)?,
            0,
            "{env_name}: imported catalog exposes DOS alias {alias:?}"
        );
    }
    Ok(())
}

fn assert_catalog_integrity(counts: &CatalogCounts, env_name: &str, data_source_id: &DataSourceId) {
    assert!(
        counts.rows > 0,
        "{env_name}: source {data_source_id:?} has no catalog rows"
    );
    assert!(
        counts.files > 0,
        "{env_name}: source {data_source_id:?} has no files"
    );
    assert!(
        counts.directories > 0,
        "{env_name}: source {data_source_id:?} has no directories"
    );
    assert_eq!(
        counts.rows,
        counts.files + counts.directories,
        "{env_name}: file/ directory counts do not cover all catalog rows"
    );
    assert!(counts.roots > 0, "{env_name}: catalog has no root node");
    assert!(
        counts.root_children > 0,
        "{env_name}: catalog root nodes have no children"
    );
    assert_eq!(
        counts.reachable, counts.rows,
        "{env_name}: not every catalog row is reachable from a root"
    );
    assert_eq!(
        counts.orphans, 0,
        "{env_name}: catalog contains orphan rows"
    );
    assert_eq!(
        counts.foreign_rows, 0,
        "{env_name}: source DB contains rows belonging to another source"
    );
    assert_eq!(
        counts.invalid_types, 0,
        "{env_name}: catalog contains an unsupported entry type"
    );
    assert_eq!(
        counts.empty_non_root_paths, 0,
        "{env_name}: non-root catalog rows contain empty paths"
    );
    assert_eq!(
        counts.files_without_size, 0,
        "{env_name}: file rows contain NULL sizes"
    );
}

#[test]
#[ignore = "requires FORENSICS_WINDOWS1_E01_FIXTURE real Windows E01 sample"]
fn windows1_catalog_integrity() {
    run_catalog_integrity_test(WINDOWS1_ENV, DataSourcePlatform::Windows);
}

#[test]
#[ignore = "requires FORENSICS_WINDOWS2_E01_FIXTURE real Windows E01 sample"]
fn windows2_catalog_integrity() {
    run_catalog_integrity_test(WINDOWS2_ENV, DataSourcePlatform::Windows);
}

#[test]
#[ignore = "requires FORENSICS_LINUX1_E01_FIXTURE real Linux E01 sample"]
fn linux1_catalog_integrity() {
    run_catalog_integrity_test(LINUX1_ENV, DataSourcePlatform::Linux);
}

#[test]
#[ignore = "requires FORENSICS_LINUX2_E01_FIXTURE real Linux E01 sample"]
fn linux2_catalog_integrity() {
    run_catalog_integrity_test(LINUX2_ENV, DataSourcePlatform::Linux);
}
