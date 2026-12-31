use std::{path::PathBuf, sync::Arc};

use domain::DataSourceKind;
use evidence_access::file_service::{SourceReadContext, SourceReadSession};
use evidence_access::source_runtime::build_derived_rbd_runtime;
use persistence_source::control as source_db;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use source_kernel::source_runtime::SourceReadScope;

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_host_efi_catalog_preserves_bootloader_and_reads_original_bytes() {
    use persistence_source::repositories::FileRepo;
    use persistence_sqlite::repositories::SourceRevisionRepo;

    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let case_conn = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseRepo::new(&case_conn).list_all().unwrap().remove(0);
    let mut checked = 0;
    for source in DataSourceRepo::new(&case_conn)
        .find_by_case(&case.id)
        .unwrap()
    {
        if source.kind != DataSourceKind::E01 || !source.name.ends_with("disk01.E01") {
            continue;
        }
        super::assert_host_source(&case_conn, &root, &source);
        let control =
            persistence_source::SourceReadSession::open_registered(&case_conn, &root, &source.id)
                .unwrap();
        let mut bootloader = None;
        FileRepo::new(&control)
            .visit_all(Some(&source.id.0), |entry| {
                if entry.path.eq_ignore_ascii_case("EFI/BOOT/BOOTX64.EFI") {
                    assert!(entry.is_file() && !entry.deleted);
                    assert!(bootloader.replace(entry.id.clone()).is_none());
                    eprintln!("{} EFI bootloader: {}", source.name, entry.path);
                }
                Ok(())
            })
            .unwrap();
        let revision = SourceRevisionRepo::new(&case_conn)
            .current(&case.id.0, &source.id.0)
            .unwrap()
            .0;
        let scope =
            evidence_access::source_runtime::acquire_catalog_scope(&case_conn, &root, &revision)
                .unwrap();
        let mut session = SourceReadSession::open_bound(&root, scope).unwrap();
        let bytes = session
            .with_context(|context| context.read_file_header_by_id(&bootloader.unwrap(), 2))
            .unwrap();
        assert_eq!(bytes, b"MZ");
        checked += 1;
    }
    assert_eq!(checked, 3);
}

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_rbd_receipts_revalidate_after_cold_case_open() {
    use domain::structure::{RunKey, RunState};
    use persistence_sqlite::repositories::StructureRunRepo;

    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let run_id = std::env::var("FORENSICS_PVE_REOPEN_RUN_ID").expect("published PVE run identity");
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let meta = CaseRepo::new(&connection).list_all().unwrap().remove(0);
    let active = source_kernel::source_db::ActiveCase::new(meta, root.clone(), connection);
    active
        .with_read::<_, persistence_sqlite::DbError>(|connection| {
            let run = StructureRunRepo::new(&connection)
                .get(&RunKey {
                    case_id: active.meta.id.0.clone(),
                    run_id,
                })
                .unwrap()
                .unwrap();
            assert_eq!(run.state, RunState::Succeeded);
            let source = DataSourceRepo::new(&connection)
                .find_by_case(&active.meta.id)
                .unwrap()
                .into_iter()
                .find(|source| source.kind == DataSourceKind::CephRbd)
                .unwrap();
            let scope =
                super::runtime_evidence::ceph_scope(&connection, &root, &run.registration.owner);
            super::assert_derived_rbd_sources(&connection, &root, &active.meta.id, &scope);
            let outputs = super::runtime_evidence::processing(
                &connection,
                &root,
                &run.registration.owner,
                &source.id,
            );
            super::runtime_evidence::assert_linux_processing(&outputs);
            assert!(
                outputs["artifacts"]["counts"]["artifactRecords"]
                    .as_u64()
                    .unwrap()
                    > 0
            );
            assert_eq!(outputs["artifacts"]["counts"]["retryableFailures"], 0);
            eprintln!(
                "Cold case open verified five unique RBD processing outputs and their receipts"
            );
            Ok(())
        })
        .unwrap();
}

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_pve_processing_replay_preserves_published_records() {
    use domain::structure::{RunKey, RunState};
    use persistence_sqlite::repositories::StructureRunRepo;

    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let run_id = std::env::var("FORENSICS_PVE_REOPEN_RUN_ID").expect("published PVE run identity");
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let meta = CaseRepo::new(&connection).list_all().unwrap().remove(0);
    let active = source_kernel::source_db::ActiveCase::new(meta, root.clone(), connection);
    active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let run = StructureRunRepo::new(&*connection)
                .get(&RunKey {
                    case_id: active.meta.id.0.clone(),
                    run_id,
                })
                .unwrap()
                .unwrap();
            assert_eq!(run.state, RunState::Succeeded);
            super::assert_derived_rbd_automatic_processing(
                connection,
                &root,
                &active.meta.id,
                &run.registration.owner,
            );
            super::assert_job_outcome(
                &*connection,
                &domain::JobId(run.registration.job_id.unwrap()),
            );
            Ok(())
        })
        .unwrap();
}

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_rbd_read_sessions_reuse_runtime_and_preserve_complete_file_bytes() {
    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let case_conn = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseRepo::new(&case_conn).list_all().unwrap().remove(0);
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case.id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::CephRbd)
        .unwrap();
    let control =
        persistence_source::SourceReadSession::open_registered(&case_conn, &root, &source.id)
            .unwrap();
    let file = super::find_file_by_linux_suffix(&control, &source.id, "/etc/passwd").unwrap();
    let global = source_db::GlobalFileId::new(source.id.clone(), file.clone()).encode();
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        &case_conn, &root, &case.id, &global.0,
    )
    .unwrap()
    .evidence_ref;
    let preview = app_services::evidence::EvidenceService::new(
        Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default()),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let handle = preview
        .open(&case_conn, &root, &case.id, &reference, None)
        .unwrap();
    let expected = preview
        .read(
            &case.id,
            &domain::evidence_io::FileRangeRequest {
                handle_id: handle.info.handle_id.clone(),
                offset: 0,
                length: 1_048_576,
            },
        )
        .unwrap()
        .range
        .raw_bytes;
    preview.close(&case.id, &handle.info.handle_id).unwrap();
    assert!(expected.windows(5).any(|bytes| bytes == b"root:"));
    let runtime =
        Arc::new(build_derived_rbd_runtime(&case_conn, &root, &case.id, &source.id).unwrap());
    let mut session =
        SourceReadSession::open_bound(&root, SourceReadScope::clone(runtime.read_scope()))
            .unwrap()
            .configured(|context| context.with_derived_rbd_runtime(runtime.clone()))
            .unwrap();
    for _ in 0..4 {
        assert_eq!(
            session
                .with_context(|context| context.read_file_header_by_id(&file, 1_048_576))
                .unwrap(),
            expected
        );
        assert_eq!(
            session.filesystem_read_metrics().filesystem_open_operations,
            1
        );
    }
    let parent = runtime
        .read_scope()
        .dependencies()
        .iter()
        .find(|reference| reference.source_id != source.id.0)
        .expect("derived RBD depends on a registered parent source");
    let foreign = persistence_source::SourceReadSession::open_registered(
        &case_conn,
        &root,
        &domain::DataSourceId(parent.source_id.clone()),
    )
    .unwrap();
    assert!(SourceReadContext::new_bound(
        &foreign,
        &case_conn,
        &root,
        SourceReadScope::clone(runtime.read_scope()),
    )
    .is_err());
    assert!(runtime.read_metrics().read_plan_session_initializations <= 3);
}

#[test]
#[ignore = "requires FORENSICS_PVE_RBD_CASE_ROOT retained private PVE cluster"]
fn retained_rbd_systemd_inputs_read_at_catalog_lengths() {
    use evidence_access::file_service::{FileServiceError, SourceReadFileHint};
    use persistence_source::repositories::SystemdUnitRepo;

    let root =
        PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("retained PVE case"));
    let case_conn = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseRepo::new(&case_conn).list_all().unwrap().remove(0);
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case.id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::CephRbd)
        .unwrap();
    let catalog =
        persistence_source::SourceReadSession::open_registered(&case_conn, &root, &source.id)
            .unwrap();
    let runtime =
        Arc::new(build_derived_rbd_runtime(&case_conn, &root, &case.id, &source.id).unwrap());
    let mut session =
        SourceReadSession::open_bound(&root, SourceReadScope::clone(runtime.read_scope()))
            .unwrap()
            .configured(|context| context.with_derived_rbd_runtime(runtime))
            .unwrap();
    let repo = SystemdUnitRepo::new(&catalog);
    let mut cursor = String::new();
    let mut checked = 0;
    loop {
        let rows = repo.catalog_page(&source.id.0, &cursor).unwrap();
        if rows.is_empty() {
            break;
        }
        cursor = rows.last().unwrap().file_id.clone();
        for row in rows {
            if !row
                .path
                .replace('\\', "/")
                .to_ascii_lowercase()
                .contains("/systemd/")
                || row.encrypted
                || row.size > 1024 * 1024
                || row
                    .unix_mode
                    .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000 | 0o120000))
            {
                continue;
            }
            let hint = SourceReadFileHint::new(
                domain::FileEntryId(row.file_id),
                source.id.clone(),
                row.partition_index.map(|index| index as usize),
                row.path,
                row.size,
                row.encrypted,
            );
            let bytes = session
                .with_context(|context| context.read_file_header_with_metadata(hint, 1024 * 1024 + 1))
                .unwrap_or_else(|error| {
                    let kind = match &error {
                        FileServiceError::Io(error) => Some(error.kind()),
                        FileServiceError::NotFound(_) => Some(std::io::ErrorKind::NotFound),
                        _ => None,
                    };
                    panic!("RBD systemd catalog input {}: read kind {kind:?}; file error variant {:?}; mode {:?}; catalog size {}", checked + 1, std::mem::discriminant(&error), row.unix_mode, row.size);
                });
            assert_eq!(
                bytes.len() as u64,
                row.size,
                "RBD systemd catalog input {} length",
                checked + 1
            );
            checked += 1;
        }
    }
    assert!(
        checked > 0,
        "retained RBD contains no readable systemd inputs"
    );
}

#[test]
#[ignore = "requires a disposable copy of the private PVE case"]
fn disposable_rbd_artifact_processing() {
    use domain::error::ServiceErrorCategory;
    use persistence_sqlite::repositories::SourceRevisionRepo;
    use source_kernel::resources::{Resources, MIB};
    use source_kernel::source_runtime::{acquire_published_scope, binding_for_scope};
    use std::sync::atomic::AtomicBool;
    use structure_runtime::runs::{
        execute_native_processing, NativeProcessingKind, NativeProcessingRequest,
    };

    let root = PathBuf::from(
        std::env::var_os("FORENSICS_PVE_RBD_DISPOSABLE_CASE_ROOT").expect("disposable PVE case"),
    )
    .canonicalize()
    .unwrap();
    assert!(root
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("rbd-artifacts-private-")));
    assert!(root.join("diagnostic-copy.marker").is_file());
    super::init_test_tracing();
    let mut case_conn =
        persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let case = CaseRepo::new(&case_conn).list_all().unwrap().remove(0);
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case.id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::CephRbd)
        .unwrap();
    let (revision, _) = SourceRevisionRepo::new(&case_conn)
        .current(&case.id.0, &source.id.0)
        .unwrap();
    let scope = acquire_published_scope(&root, &revision).unwrap();
    let capture = binding_for_scope(&scope).capture().clone();
    let limits = Resources {
        bytes: 1020 * MIB,
        metadata: 128 * MIB,
        readers: 16,
        handles: 512,
        workers: 8,
        cpu: 4,
        catalogs: 4,
        io_domains: 4,
    };
    let budget = source_kernel::resources::global_pool()
        .bounded_scope(limits, None)
        .unwrap();
    let pool = budget.pool();
    let result = execute_native_processing(NativeProcessingRequest {
        case_conn: &mut case_conn,
        case_root: &root,
        capture,
        scope,
        cancel: Arc::new(AtomicBool::new(false)),
        run_budget: pool.clone(),
        kind: NativeProcessingKind::Artifacts,
        analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
        projection_policy: Default::default(),
        max_workers: Some(4),
        read_runtime: Default::default(),
        run_id: "private-rbd-artifacts-diagnostic",
        progress: None,
    });
    match result {
        Ok(output) => {
            assert!(output.counts.artifact_records > 0);
            assert_eq!(output.counts.retryable_failures, 0);
            assert!(pool.snapshot().1.bytes <= limits.bytes);
            eprintln!(
                "RBD artifact processing: scanned={}, failed={}, artifacts={}",
                output.counts.scanned_inputs,
                output.counts.failed_inputs,
                output.counts.artifact_records
            );
        }
        Err(error) => {
            // Keep the precise local diagnostic in the disposable case, not
            // in captured test output (the text may contain evidence paths).
            std::fs::write(root.join("native-artifacts-error.txt"), error.to_string()).unwrap();
            panic!("RBD artifact processing failed: {:?}", error.category());
        }
    }
}
