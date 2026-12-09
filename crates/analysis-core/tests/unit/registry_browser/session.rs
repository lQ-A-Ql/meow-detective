use super::*;
use crate::tests::registry_hive as hive_fixture;
use domain::{
    evidence_lineage::EvidenceRef,
    registry_browser::{
        RegistryHiveOpenRequest, RegistryHiveSession, RegistryHiveView, RegistrySearchRequest,
    },
};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    source_revision_repo::SourceRevisionRepo,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
crate::native_source_test_support!();

struct Fixture {
    registry: RegistryBrowserRegistry,
    preview: Arc<evidence_access::file_service::PreviewRuntimeRegistry>,
    bitlocker: Arc<evidence_access::bitlocker_runtime::BitLockerUnlockRegistry>,
    conn: rusqlite::Connection,
    source_conn: rusqlite::Connection,
    case: domain::CaseMeta,
    root: PathBuf,
    file_ref: EvidenceRef,
    _workspace: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/registry-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let workspace = tempfile::tempdir_in(scratch).unwrap();
        let (case, root, conn) =
            test_support::create_case(&workspace.path().join("cases"), "registry");
        let evidence = workspace.path().join("evidence");
        std::fs::create_dir(&evidence).unwrap();
        let bytes = hive_fixture::hive_bytes();
        std::fs::write(evidence.join("SOFTWARE"), &bytes).unwrap();
        let source = domain::DataSource {
            id: domain::DataSourceId("source".into()),
            name: "source".into(),
            source_path: evidence,
            kind: domain::DataSourceKind::LogicalDirectory,
            imported_at: chrono::Utc::now(),
            provenance: domain::DataSourceProvenance::unknown(),
        };
        let mut storage = DataSourceStorage::source_db("source", Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&conn)
            .insert_with_storage(&case.id, &source, &storage)
            .unwrap();
        let revision = SourceRevisionRepo::new(&conn)
            .bind(
                &case.id.0,
                "source",
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId::new("registry-browser-fixture").unwrap(),
                    bytes.len() as u64,
                    Some(infrastructure::hashing::sha256_bytes(&bytes)),
                ),
                true,
            )
            .unwrap();
        let source_conn = persistence_source::control::open_source_db(&root, &source.id).unwrap();
        DataSourceRepo::new(&source_conn)
            .upsert_source_local_metadata(&case.id, &source)
            .unwrap();
        FileRepo::new(&source_conn)
            .insert_batch(&[domain::FileEntry {
                id: domain::FileEntryId("hive".into()),
                parent_id: None,
                data_source_id: source.id,
                path: "SOFTWARE".into(),
                name: "SOFTWARE".into(),
                entry_type: domain::EntryType::File,
                size: Some(bytes.len() as u64),
                ext: None,
                deleted: false,
                hidden: false,
                system: false,
                encrypted: false,
                read_only: false,
                archive: false,
                unix_mode: None,
                created_at: None,
                modified_at: None,
                accessed_at: None,
                changed_at: None,
                hash_sha256: None,
            }])
            .unwrap();
        let store = persistence_source::runtime::open_store_for_write(&source_conn)
            .unwrap()
            .unwrap();
        persistence_source::fjall::replace_source_generation(
            &store,
            "source",
            "registry-browser-session",
            &"a".repeat(64),
        )
        .unwrap();
        drop(store);
        test_support::mark_source_projection_complete(&source_conn, "source");
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            &conn, &root, &revision,
        )
        .unwrap();
        let file_ref = EvidenceRef::file(
            scope.generation_ref().unwrap(),
            domain::FileEntryId("hive".into()),
        )
        .unwrap();
        drop(scope);
        Self {
            registry: RegistryBrowserRegistry::default(),
            preview: Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default()),
            bitlocker: Arc::new(
                evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default(),
            ),
            conn,
            source_conn,
            case,
            root,
            file_ref,
            _workspace: workspace,
        }
    }

    fn context(&self) -> RegistryBrowserContext<'_> {
        RegistryBrowserContext {
            case_conn: &self.conn,
            case_root: &self.root,
            case_id: &self.case.id,
            bitlocker: &self.bitlocker,
            preview: &self.preview,
        }
    }

    fn open(&self) -> RegistryHiveSession {
        crate::registry_browser_service::open_hive(
            &self.registry,
            &self.context(),
            RegistryHiveOpenRequest {
                file_ref: self.file_ref.clone(),
                view: RegistryHiveView::Base,
            },
        )
        .unwrap()
    }

    fn log_entry(&self, bytes: Option<&[u8]>) {
        let mut entry = FileRepo::new(&self.source_conn)
            .find_by_id(&domain::FileEntryId("hive".into()))
            .unwrap()
            .unwrap();
        entry.id = domain::FileEntryId("log".into());
        entry.name = "SOFTWARE.LOG1".into();
        entry.path = "SOFTWARE.LOG1".into();
        entry.size = Some(bytes.map_or(16, |value| value.len() as u64));
        if let Some(bytes) = bytes {
            let path = DataSourceRepo::new(&self.conn)
                .source_path(&domain::DataSourceId("source".into()))
                .unwrap();
            std::fs::write(PathBuf::from(path).join(&entry.path), bytes).unwrap();
        }
        FileRepo::new(&self.source_conn)
            .insert_batch(&[entry])
            .unwrap();
        let store = persistence_source::runtime::open_store_for_write(&self.source_conn)
            .unwrap()
            .unwrap();
        persistence_source::fjall::replace_source_generation(
            &store,
            "source",
            "registry-log-input",
            &"c".repeat(64),
        )
        .unwrap();
    }

    fn log_scope(
        &self,
    ) -> (
        source_kernel::source_runtime::read_scope::SourceReadScope,
        Vec<crate::registry_browser_service::companion_logs::LogSource>,
    ) {
        let source = SourceRevisionRepo::new(&self.conn)
            .current(&self.case.id.0, "source")
            .unwrap()
            .0;
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            &self.conn, &self.root, &source,
        )
        .unwrap();
        let global = persistence_source::control::GlobalFileId::new(
            domain::DataSourceId("source".into()),
            domain::FileEntryId("hive".into()),
        );
        let companions = FileRepo::new(&self.source_conn)
            .registry_log_companions(&global.data_source_id, "SOFTWARE")
            .unwrap();
        let mut logs =
            crate::registry_browser_service::companion_logs::sources(companions, "SOFTWARE");
        let scope = crate::registry_browser_service::opening_input::bind(
            &self.context(),
            &self.source_conn,
            &global,
            scope,
            &mut logs,
        )
        .unwrap();
        (scope, logs)
    }
}

#[test]
fn actual_hive_session_keeps_the_opened_file_reference_and_reuses_snapshot() {
    let fixture = Fixture::new();
    let session = fixture.open();
    assert_eq!(session.file_ref, fixture.file_ref);
    assert_eq!(session.hive.file_ref, fixture.file_ref);
    assert_eq!(
        &session.source.source_revision,
        fixture.file_ref.source().unwrap()
    );
    assert_ne!(
        session.source.input_fingerprint,
        session.source.source_revision.revision.to_string()
    );
    let source =
        source_for_session(&fixture.registry, &fixture.context(), &session.session_id).unwrap();
    assert_eq!(source, session.source);
    let (input, scope) =
        task_input_for_session(&fixture.registry, &fixture.context(), &session.session_id).unwrap();
    assert_eq!(input.file_ref, fixture.file_ref);
    assert_eq!(input.source_fingerprint, session.source.input_fingerprint);
    scope.validate_full().unwrap();
    let key = crate::registry_browser_service::resolve_key(
        &fixture.registry,
        &fixture.context(),
        domain::registry_browser::RegistryKeyResolveRequest {
            session_id: session.session_id,
            key_path: String::new(),
        },
    )
    .unwrap();
    assert_eq!(key.name, "ROOT");
    assert_eq!(fixture.registry.stats().unwrap().hive_reads, 1);
}

#[test]
fn source_generation_changing_during_a_read_discards_result_and_releases_session() {
    let fixture = Fixture::new();
    let session = fixture.open();
    let result = with_session(
        &fixture.registry,
        &fixture.context(),
        &session.session_id,
        |_| {
            fixture
                .preview
                .invalidate_source(&fixture.case.id.0, "source")
                .unwrap();
            Ok(123u32)
        },
    );
    assert!(matches!(result, Err(RegistryBrowserError::ExpiredSession)));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 0);
}

#[test]
fn stale_catalog_reference_is_rejected_before_hive_bytes_are_read() {
    let fixture = Fixture::new();
    let repository = FileRepo::new(&fixture.source_conn);
    let mut entry = repository
        .find_by_id(&domain::FileEntryId("hive".into()))
        .unwrap()
        .unwrap();
    entry.archive = true;
    repository.insert_batch(&[entry]).unwrap();
    let store = persistence_source::runtime::open_store_for_write(&fixture.source_conn)
        .unwrap()
        .unwrap();
    persistence_source::fjall::replace_source_generation(
        &store,
        "source",
        "catalog-replaced",
        &"b".repeat(64),
    )
    .unwrap();
    drop(store);
    let current = evidence_access::source_runtime::content::acquire_catalog_scope(
        &fixture.conn,
        &fixture.root,
        fixture.file_ref.source().unwrap(),
    )
    .unwrap();
    assert_ne!(
        &current.generation_ref().unwrap(),
        fixture.file_ref.generation().unwrap()
    );
    drop(current);
    let result = crate::registry_browser_service::open_hive(
        &fixture.registry,
        &fixture.context(),
        RegistryHiveOpenRequest {
            file_ref: fixture.file_ref.clone(),
            view: RegistryHiveView::Base,
        },
    );
    assert!(
        matches!(result, Err(RegistryBrowserError::ExpiredSession)),
        "unexpected stale catalog response: {result:?}"
    );
    assert_eq!(fixture.registry.stats().unwrap().hive_reads, 0);
}

#[test]
fn stale_source_revision_is_rejected_even_with_the_same_local_file_id() {
    let fixture = Fixture::new();
    let bytes = hive_fixture::hive_bytes();
    SourceRevisionRepo::new(&fixture.conn)
        .bind(
            &fixture.case.id.0,
            "source",
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId::new("replacement-acquisition").unwrap(),
                bytes.len() as u64,
                Some(infrastructure::hashing::sha256_bytes(&bytes)),
            ),
            true,
        )
        .unwrap();
    let result = crate::registry_browser_service::open_hive(
        &fixture.registry,
        &fixture.context(),
        RegistryHiveOpenRequest {
            file_ref: fixture.file_ref.clone(),
            view: RegistryHiveView::Base,
        },
    );
    assert!(matches!(result, Err(RegistryBrowserError::ExpiredSession)));
    assert_eq!(fixture.registry.stats().unwrap().hive_reads, 0);
}

#[test]
fn search_discards_results_if_the_session_is_retired_while_scanning() {
    let fixture = Fixture::new();
    let session = fixture.open();
    let preview = fixture.preview.clone();
    let case_id = fixture.case.id.0.clone();
    let invalidated = AtomicBool::new(false);
    let result = crate::registry_browser_service::search_hive_with_cancel(
        &fixture.registry,
        &fixture.context(),
        RegistrySearchRequest {
            session_id: session.session_id,
            query: "ROOT".into(),
        },
        &AtomicBool::new(false),
        &|_, _| {
            if !invalidated.swap(true, Ordering::AcqRel) {
                preview.invalidate_source(&case_id, "source").unwrap();
            }
        },
        transport::registry_browser::sizing(),
    );
    assert!(invalidated.load(Ordering::Acquire));
    assert!(matches!(result, Err(RegistryBrowserError::ExpiredSession)));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 0);
}

#[test]
fn recovered_input_scope_binds_selected_companion_files() {
    let fixture = Fixture::new();
    fixture.log_entry(Some(b"registry log snapshot"));
    let (scope, logs) = fixture.log_scope();
    assert_eq!(
        logs[0].metadata.status,
        domain::registry_browser::RegistryLogStatus::NotSelected
    );
    scope.validate_full().unwrap();
    let source = scope.source().clone();
    let base = evidence_access::source_runtime::content::acquire_catalog_scope(
        &fixture.conn,
        &fixture.root,
        &source,
    )
    .unwrap();
    let global = persistence_source::control::GlobalFileId::new(
        domain::DataSourceId("source".into()),
        domain::FileEntryId("hive".into()),
    );
    let base = crate::registry_browser_service::opening_input::bind(
        &fixture.context(),
        &fixture.source_conn,
        &global,
        base,
        &mut [],
    )
    .unwrap();
    assert_eq!(base.source(), scope.source());
    assert_eq!(base.generation_identity(), scope.generation_identity());
    assert_ne!(base.fingerprint(), scope.fingerprint());
    assert_eq!(fixture.registry.stats().unwrap().hive_reads, 0);
}

#[test]
fn unavailable_companion_is_excluded_before_any_log_payload_is_read() {
    let fixture = Fixture::new();
    fixture.log_entry(None);
    let (scope, logs) = fixture.log_scope();
    assert_eq!(
        logs[0].metadata.status,
        domain::registry_browser::RegistryLogStatus::Unavailable
    );
    assert!(logs[0].bytes.is_none());
    scope.validate_full().unwrap();
    assert_eq!(fixture.registry.stats().unwrap().log_reads, 0);
}
