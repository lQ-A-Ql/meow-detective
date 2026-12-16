#[path = "support/evidence_case.rs"]
mod fixture;
#[path = "nested_evidence/revision_binding.rs"]
mod revision_binding;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;
use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use app_services::{
    bitlocker_service::{
        inspect_bitlocker_volume, BitLockerKeyStore, BitLockerKeyStoreError,
        BitLockerRuntimeContext, BitLockerServiceError,
    },
    evidence::EvidenceService,
    nested_evidence_service,
};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service::PreviewRuntimeRegistry;
use import_core::import_precheck::ImportSourceConfig;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{datasource_repo::DataSourceRepo, job_repo::JobRepo};
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use std::sync::{atomic::AtomicBool, Arc};
use volume_bitlocker::{MetadataFingerprint, PersistedKeyBlob};

#[derive(Default)]
struct EmptyKeyStore;

impl BitLockerKeyStore for EmptyKeyStore {
    fn load(
        &self,
        _fingerprint: &MetadataFingerprint,
    ) -> Result<Option<PersistedKeyBlob>, BitLockerKeyStoreError> {
        Ok(None)
    }

    fn store(
        &self,
        _fingerprint: &MetadataFingerprint,
        _blob: PersistedKeyBlob,
    ) -> Result<(), BitLockerKeyStoreError> {
        Ok(())
    }

    fn delete(&self, _fingerprint: &MetadataFingerprint) -> Result<bool, BitLockerKeyStoreError> {
        Ok(false)
    }
}

fn vhd_bytes() -> Vec<u8> {
    let mut bytes = testing::builders::ext4::minimal_ext4_image();
    let size = bytes.len() as u64;
    let mut footer = [0u8; 512];
    footer[..8].copy_from_slice(b"conectix");
    footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    footer[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    footer[40..48].copy_from_slice(&size.to_be_bytes());
    footer[48..56].copy_from_slice(&size.to_be_bytes());
    footer[60..64].copy_from_slice(&2u32.to_be_bytes());
    let sum: u32 = footer.iter().map(|byte| u32::from(*byte)).sum();
    footer[64..68].copy_from_slice(&(!sum).to_be_bytes());
    bytes.extend_from_slice(&footer);
    bytes
}
fn setup() -> fixture::EvidenceCase {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/nested-evidence");
    std::fs::create_dir_all(&workspace).unwrap();
    let temp = tempfile::tempdir_in(workspace).unwrap();
    let active = app_services::case_service::create_case(
        &temp.path().join("cases"),
        "nested-evidence",
        None,
    )
    .unwrap();
    let case = fixture::EvidenceCase { temp, active };
    let evidence = case.temp.path().join("nested-parent");
    std::fs::create_dir(&evidence).unwrap();
    let bytes = vhd_bytes();
    std::fs::write(evidence.join("child.vhd"), &bytes).unwrap();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let source = case.building_source(
                conn,
                "parent",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "parent", "child", "child.vhd", bytes.len() as u64);
            Ok(())
        })
        .unwrap();
    case
}
#[test]
fn nested_pipeline_reuses_registered_id_and_exposes_child_catalog_and_bytes() {
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_test_writer()
        .finish();
    let _logging = tracing::subscriber::set_default(subscriber);
    let case = setup();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let revision = parent_revision(conn, &case);
            let prepared = materialize(conn, &case, &revision).unwrap();
            assert!(prepared
                .probe
                .as_ref()
                .is_some_and(|probe| !probe.partitions.is_empty()));
            let result = prepared.result;
            let prepared_probe = prepared.probe;
            let repeated = materialize(conn, &case, &revision).unwrap();
            assert_eq!(
                result.derived_data_source_id,
                repeated.result.derived_data_source_id
            );
            let inputs =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .inputs(&case.active.meta.id.0, &result.derived_data_source_id)
                .unwrap();
            assert_eq!(inputs.len(), 1);
            assert_eq!(inputs[0].source_id, "parent");
            assert_eq!(
                inputs[0],
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, "parent")
                .unwrap()
                .0
            );
            assert_eq!(result.lineage.parent_file_ref.local_id(), Some("child"));
            let source = DataSourceRepo::new(conn)
                .find_by_case(&case.active.meta.id)?
                .into_iter()
                .find(|source| source.id.0 == result.derived_data_source_id)
                .unwrap();
            let job = JobRepo::new(conn).create(&case.active.meta.id.0, "nestedImport")?;
            assert_eq!(source.kind, domain::DataSourceKind::NestedRange);
            assert!(!case
                .active
                .case_root
                .join("derived/nested-evidence")
                .exists());
            let mut config =
                ImportSourceConfig::for_nested_range(&source, domain::DataSourcePlatform::Linux);
            config.prepared_probe = prepared_probe;
            let cancel = Arc::new(AtomicBool::new(false));
            unified_import::execute(
                conn,
                &case.active.meta.id,
                &case.active.case_root,
                config,
                &job,
                unified_import::ImportSettings {
                    cancel: &cancel,
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
                    capabilities: &StructureRunCapabilityPort::ordinary(),
                },
            )
            .unwrap();
            assert_eq!(
                DataSourceRepo::new(conn)
                    .find_by_case(&case.active.meta.id)?
                    .len(),
                2
            );
            assert_eq!(
                DataSourceRepo::new(conn)
                    .find_storage(&source.id)?
                    .unwrap()
                    .import_state,
                "ready"
            );
            let summaries = evidence_access::file_service::get_data_sources_for_case(
                conn,
                &case.active.case_root,
                &case.active.meta.id,
            )
            .unwrap();
            let derived_summary = summaries
                .iter()
                .find(|summary| summary.id == source.id.0)
                .unwrap();
            let derivation = derived_summary.derivation.as_ref().unwrap();
            assert_eq!(derivation.relation_kind, "nested_range");
            assert_eq!(derivation.parents[0].data_source_id, "parent");
            assert_eq!(derivation.parents[0].name, "parent");
            assert_eq!(
                derivation.locator.as_ref().unwrap().nested_file_path,
                "child.vhd"
            );
            let ready = source_kernel::source_db::open_ready_source_read_only_by_id(
                conn,
                &case.active.case_root,
                &case.active.meta.id,
                &source.id,
            )
            .unwrap();
            let partition_index = evidence_access::partition_query_service::PartitionQueryRepo::new(
                &ready.connection,
            )
            .find_by_data_source(&source.id.0)?
            .first()
            .expect("nested source partition")
            .partition_index as u32;
            let preview_runtime = Arc::new(PreviewRuntimeRegistry::default());
            let bitlocker_runtime = Arc::new(BitLockerUnlockRegistry::default());
            let key_store = EmptyKeyStore;
            let revision =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    conn,
                )
                .current(&case.active.meta.id.0, &source.id.0)?
                .0;
            let inspection = app_services::bitlocker_service::resolve_bitlocker_volume(
                conn,
                &case.active.case_root,
                &revision,
                partition_index,
            )
            .and_then(|volume| {
                inspect_bitlocker_volume(
                    &volume,
                    BitLockerRuntimeContext::new(&preview_runtime, &bitlocker_runtime, &key_store),
                )
            });
            assert!(matches!(
                inspection,
                Err(BitLockerServiceError::NotBitLocker {
                    partition_index: inspected
                }) if inspected == partition_index
            ));
            let file = FileRepo::new(&ready.connection)
                .find_by_partition_and_path(&source.id, partition_index as usize, "test.txt")?
                .expect("browsable nested ext4 file");
            let file_id =
                persistence_source::control::encode_source_scoped_id(&source.id, &file.id.0);
            let file_ref = case.file_reference(conn, &file_id);
            let evidence = EvidenceService::new(preview_runtime.clone(), bitlocker_runtime.clone());
            let opened = evidence
                .open(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &file_ref,
                    None,
                )
                .unwrap();
            let range = evidence
                .read(
                    &case.active.meta.id,
                    &domain::evidence_io::FileRangeRequest {
                        handle_id: opened.info.handle_id.clone(),
                        offset: 0,
                        length: 11,
                    },
                )
                .unwrap();
            assert_eq!(&range.source_revision, file_ref.source().unwrap());
            let bytes = range.range.raw_bytes;
            assert_eq!(bytes, b"Hello World");
            assert_eq!(
                nested_evidence_service::list_for_parent(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    result.lineage.parent_file_ref.source().unwrap(),
                )
                .unwrap()[0]
                    .derived_data_source_id
                    .as_deref(),
                Some(source.id.0.as_str())
            );
            assert_eq!(
                std::fs::read(case.temp.path().join("nested-parent/child.vhd")).unwrap(),
                vhd_bytes()
            );
            change_parent_revision(&case);
            assert!(evidence
                .read(
                    &case.active.meta.id,
                    &domain::evidence_io::FileRangeRequest {
                        handle_id: opened.info.handle_id.clone(),
                        offset: 0,
                        length: 11,
                    },
                )
                .is_err());
            assert!(evidence
                .close(&case.active.meta.id, &opened.info.handle_id)
                .unwrap());
            assert_eq!(preview_runtime.stats().unwrap().session_count, 0);
            Ok(())
        })
        .unwrap();
}
#[test]
fn cancelled_registration_leaves_no_derived_source_and_retry_succeeds() {
    let case = setup();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let cancel = AtomicBool::new(true);
            let revision = parent_revision(conn, &case);
            let reference = case.file_reference(conn, "ds:parent:child");
            let result = nested_evidence_service::register_fixed_vhd_range(
                conn,
                &case.active.case_root,
                &case.active.meta.id,
                &reference,
                &revision,
                &cancel,
            );
            assert!(matches!(
                result,
                Err(nested_evidence_service::NestedEvidenceError::Cancelled)
            ));
            assert_eq!(
                DataSourceRepo::new(conn)
                    .find_by_case(&case.active.meta.id)?
                    .len(),
                1
            );
            assert!(!case
                .active
                .case_root
                .join("derived/nested-evidence")
                .exists());
            assert!(materialize(conn, &case, &revision).is_ok());
            Ok(())
        })
        .unwrap();
}
#[test]
fn invalid_fixed_vhd_footer_prevents_registration() {
    let case = setup();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let path = case.temp.path().join("nested-parent/child.vhd");
            let mut bytes = std::fs::read(&path).unwrap();
            let footer = bytes.len() - 512;
            bytes[footer] ^= 1;
            std::fs::write(path, bytes).unwrap();
            let revision = parent_revision(conn, &case);
            assert!(materialize(conn, &case, &revision).is_err());
            assert_eq!(
                DataSourceRepo::new(conn)
                    .find_by_case(&case.active.meta.id)?
                    .len(),
                1
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn changed_parent_revision_rejects_reuse() {
    let case = setup();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let revision = parent_revision(conn, &case);
            materialize(conn, &case, &revision).unwrap();
            change_parent_revision(&case);
            assert_ne!(parent_revision(conn, &case), revision);
            assert!(materialize(conn, &case, &revision).is_err());
            Ok(())
        })
        .unwrap();
}

fn change_parent_revision(case: &fixture::EvidenceCase) {
    let path = case.temp.path().join("nested-parent/child.vhd");
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
        .unwrap();
}

fn materialize(
    conn: &mut CaseWriteSession,
    case: &fixture::EvidenceCase,
    revision: &str,
) -> Result<
    nested_evidence_service::NestedEvidenceMaterialized,
    nested_evidence_service::NestedEvidenceError,
> {
    let reference = case.file_reference(conn, "ds:parent:child");
    nested_evidence_service::register_fixed_vhd_range(
        conn,
        &case.active.case_root,
        &case.active.meta.id,
        &reference,
        revision,
        &AtomicBool::new(false),
    )
}

fn parent_revision(conn: &(impl CaseReadAccess + ?Sized), case: &fixture::EvidenceCase) -> String {
    evidence_access::digest_service::identity::snapshot(
        conn,
        &case.active.case_root,
        &case.active.meta.id,
        &evidence_access::digest_service::DigestTarget {
            data_source_id: Some("parent"),
            file_id: Some("ds:parent:child"),
            partition_index: None,
        },
    )
    .unwrap()
    .revision
}
