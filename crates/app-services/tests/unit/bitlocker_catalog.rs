use std::sync::Arc;

use std::{collections::BTreeSet, path::PathBuf, sync::atomic::AtomicBool};

use domain::{
    structure::{
        AcquisitionId, ActivityState, EvidenceRequirement, ReadPriority, RunOwner, RunState,
        SourceCaptureRef, SourceRevisionContent, StructureGoal, StructureRequest,
        StructureResourcePolicy, StructureSubmission, TargetFailure, VersionSelection,
    },
    CaseId, DataSource, DataSourceKind, DataSourcePlatform,
};
use evidence_access::source_runtime as content;
use import_core::catalog::build_native_catalog;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::prepare_import_source_config_with_kind;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::RuntimeReport;
use structure_runtime::structure_runtime::RuntimeStart;
use structure_runtime::structure_runtime::UnlockedCatalogResult;
use structure_runtime::structure_runtime::VolumeRegistrationPort;
use volume_bitlocker::{read_volume_identities, unlock_volume_with_recovery_password, Passphrase};

struct Fixture {
    root: tempfile::TempDir,
    connection: persistence_sqlite::CaseWriteSession,
    case: CaseId,
    source: DataSource,
    identity: import_core::catalog::BitLockerCatalogIdentity,
    registry: Arc<evidence_access::bitlocker_runtime::BitLockerUnlockRegistry>,
    preview: Arc<evidence_access::file_service::PreviewRuntimeRegistry>,
    cancel: Arc<AtomicBool>,
}

#[test]
#[ignore = "requires FORENSICS_BITLOCKER_PRIVATE_LIUYANG_E01 and FORENSICS_BITLOCKER_PRIVATE_LIUYANG_RECOVERY_PASSWORD"]
fn unlocked_catalog_analysis_uses_registered_readers_and_confirms_result() {
    let mut fixture = Fixture::new();
    let (_, catalog_state) = fixture.execute_common();
    assert!(matches!(
        catalog_state,
        RunState::Succeeded | RunState::Partial
    ));

    let mut request = fixture.request(vec![]);
    request.goals = BTreeSet::from([StructureGoal::Analyze]);
    request.analysis_profiles = BTreeSet::from(["native-artifacts".into()]);
    let owner = fixture.queued(&request);
    let capabilities = fixture.capabilities();
    let state = structure_runtime::runs::execute_structure_run(
        structure_runtime::runs::StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case,
            owner: &owner,
            cancel: &fixture.cancel,
            capabilities: &capabilities,
        },
    )
    .unwrap();
    assert!(matches!(state, RunState::Succeeded | RunState::Partial));
    let capability =
        persistence_sqlite::repositories::SourceCapabilityRepo::new(&fixture.connection)
            .get(&fixture.case.0, &fixture.source.id.0, "artifacts")
            .unwrap()
            .unwrap();
    let receipt_id = capability.result_receipt_id.as_deref().unwrap();
    let receipt = persistence_sqlite::repositories::StructureReceiptRepo::new(&fixture.connection)
        .confirmed_snapshot(&fixture.case.0, receipt_id)
        .unwrap()
        .unwrap();
    let result = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &fixture.identity.capture.source,
        receipt_id,
    )
    .unwrap();
    assert_eq!(result.receipt, receipt);
    assert_eq!(receipt.attempt.attempt_id, owner.attempt_id);
    assert_eq!(receipt.attempt.owner, owner.owner_id);
    assert!(result.output["counts"]["scannedInputs"].as_u64().unwrap() > 0);
    assert_eq!(result.output["counts"]["retryableFailures"], 0);
    assert!(!result.output["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning
            .as_str()
            .unwrap()
            .contains("BitLocker volume is locked")));
}

impl Fixture {
    fn new() -> Self {
        let image =
            PathBuf::from(std::env::var_os("FORENSICS_BITLOCKER_PRIVATE_LIUYANG_E01").unwrap());
        let password =
            std::env::var("FORENSICS_BITLOCKER_PRIVATE_LIUYANG_RECOVERY_PASSWORD").unwrap();
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/bitlocker-catalog");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let mut connection =
            persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db"))
                .unwrap();
        connection.run_migrations().unwrap();

        let case = CaseId(uuid::Uuid::new_v4().to_string());
        persistence_sqlite::test_fixtures::insert_case(&connection, &case.0, "BitLocker catalog")
            .unwrap();
        let config = prepare_import_source_config_with_kind(
            image.to_str().unwrap(),
            DataSourcePlatform::Windows,
            None,
            Some(DataSourceKind::E01),
        )
        .unwrap();
        let source = evidence_access::datasource_service::attach_data_source_with_storage(
            &connection,
            &case,
            "Encrypted evidence",
            &image,
            DataSourceKind::E01,
            DataSourcePlatform::Windows,
            None,
        )
        .unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let factory =
            evidence_access::source_runtime::open_factory(&image, &DataSourceKind::E01).unwrap();
        let content = content::capture_source_content_factory(
            &image,
            &DataSourceKind::E01,
            &factory,
            &cancel,
        )
        .unwrap();
        let acquisition = AcquisitionId(uuid::Uuid::new_v4().to_string());
        let revision = SourceRevisionRepo::new(&connection)
            .bind(
                &case.0,
                &source.id.0,
                &SourceRevisionContent::observed(
                    acquisition.clone(),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                false,
            )
            .unwrap();
        let control = persistence_source::control::open_source_db(root.path(), &source.id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&case, &source)
            .unwrap();
        content::persist_registered_content(&control, &revision, &content).unwrap();
        drop(control);
        let capture = SourceCaptureRef::new(revision, acquisition).unwrap();
        let job = JobRepo::new(&connection)
            .create(&case.0, "native_catalog")
            .unwrap();
        build_native_catalog(NativeCatalogRequest {
            connection: &mut connection,
            case_id: &case,
            case_root: root.path(),
            source: &source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Frozen(capture.clone()),
            cancel: &cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap();
        let input = crate::bitlocker_service::source::open_source_read_only(
            &connection,
            root.path(),
            &capture.source,
            5,
        )
        .unwrap();
        let mut window = crate::bitlocker_service::source::open_partition_window(&input).unwrap();
        let identities = read_volume_identities(&mut window).unwrap();
        let verified =
            unlock_volume_with_recovery_password(&mut window, &Passphrase::new(password)).unwrap();
        let registry =
            Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default());
        let registered = registry
            .register_verified(&case.0, &source.id.0, 5, verified)
            .unwrap();
        let mut plaintext =
            crate::bitlocker_service::source::open_registered_plaintext(&input, &case, &registry)
                .unwrap();
        let filesystem =
            crate::bitlocker_service::source::probe_plaintext_filesystem(plaintext.as_mut())
                .unwrap()
                .unwrap();
        assert_eq!(filesystem, "NTFS");
        assert!(identities.iter().any(|identity| {
            volume_bitlocker::MetadataFingerprint::from_metadata(&identity.metadata)
                == *registered.scope().metadata_fingerprint()
        }));
        let identity = import_core::catalog::BitLockerCatalogIdentity {
            capture,
            partition_index: 5,
            partition_offset: input.partition.offset,
            partition_length: input.partition.length,
            metadata_fingerprint: registered.scope().metadata_fingerprint().as_str().into(),
            filesystem,
        };
        Self {
            root,
            connection,
            case,
            source,
            identity,
            registry,
            preview: Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default()),
            cancel,
        }
    }

    fn execute_common(&mut self) -> (RunOwner, RunState) {
        let request = self.request(vec![]);
        let owner = self.queued(&request);
        let capabilities = self.capabilities();
        let state = structure_runtime::runs::execute_structure_run(
            structure_runtime::runs::StructureRunExecution {
                connection: &mut self.connection,
                case_root: self.root.path(),
                active_case_id: &self.case,
                owner: &owner,
                cancel: &self.cancel,
                capabilities: &capabilities,
            },
        )
        .unwrap();
        (owner, state)
    }

    fn request(&self, captures: Vec<SourceCaptureRef>) -> StructureRequest {
        StructureRequest {
            case_id: self.case.0.clone(),
            source_scope: std::iter::once(self.identity.capture.clone())
                .chain(captures)
                .collect(),
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Inventory]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: StructureResourcePolicy {
                bytes: 1024 * 1024 * 1024,
                readers: 4,
                handles: 16,
                cpu: 1,
                io_domains: 1,
                priority: ReadPriority::Normal,
                deadline_unix_ms: None,
                active_work_items: 16,
                page_rows: 512,
                page_bytes: 1024 * 1024,
            },
            adapter_hints: BTreeSet::from([
                self.identity.request_hint().unwrap(),
                "bitlocker-catalog".into(),
                "native-namespace".into(),
                "native-catalog".into(),
            ]),
        }
    }

    fn running(&self, request: &StructureRequest) -> RunOwner {
        let owner = self.queued(request);
        StructureRunRepo::new(&self.connection)
            .transition(&owner, RunState::Queued, RunState::Running)
            .unwrap();
        owner
    }

    fn queued(&self, request: &StructureRequest) -> RunOwner {
        let submission = StructureSubmission::from_registered(request).unwrap();
        structure_runtime::runs::submit_structure_run(
            &self.connection,
            &self.case,
            &submission,
            &uuid::Uuid::new_v4().to_string(),
            None,
        )
        .unwrap()
        .run
        .registration
        .owner
    }

    fn capabilities(&self) -> crate::structure_run_capabilities::StructureRunCapabilityPort {
        crate::structure_run_capabilities::StructureRunCapabilityPort::with_bitlocker(
            Arc::clone(&self.preview),
            Arc::clone(&self.registry),
        )
    }

    fn resume(
        &mut self,
        request: &StructureRequest,
        owner: &RunOwner,
        capabilities: &crate::structure_run_capabilities::StructureRunCapabilityPort,
    ) -> RuntimeReport {
        let mut registry = registered_registry().unwrap();
        register_published_catalog(&mut registry).unwrap();
        let scope = source_scope_id(request).unwrap();
        let mut seeds = request
            .source_scope
            .iter()
            .map(|capture| published_source_seed(&self.connection, capture, &scope).unwrap())
            .collect();
        capabilities
            .configure(self.connection.read(), request, &mut registry, &mut seeds)
            .unwrap();
        run(
            RuntimeStart {
                connection: &mut self.connection,
                case_root: self.root.path(),
                request,
                registry: &registry,
                owner,
                submission: &domain::structure::StructureSubmission::from_registered(request)
                    .unwrap(),
                cancel: &self.cancel,
            },
            seeds,
            vec![],
        )
        .unwrap()
    }

    fn independent_capture(&mut self) -> SourceCaptureRef {
        let path = self.root.path().join("independent-evidence");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(
            path.join("readme.txt"),
            b"Independent collected directory\n",
        )
        .unwrap();
        let source = evidence_access::datasource_service::attach_data_source_with_storage(
            &self.connection,
            &self.case,
            "Independent input",
            &path,
            DataSourceKind::LogicalDirectory,
            DataSourcePlatform::Unknown,
            None,
        )
        .unwrap();
        let config = prepare_import_source_config_with_kind(
            path.to_str().unwrap(),
            DataSourcePlatform::Unknown,
            None,
            Some(DataSourceKind::LogicalDirectory),
        )
        .unwrap();
        let job = JobRepo::new(&self.connection)
            .create(&self.case.0, "native_catalog")
            .unwrap();
        build_native_catalog(NativeCatalogRequest {
            connection: &mut self.connection,
            case_root: self.root.path(),
            case_id: &self.case,
            source: &source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(AcquisitionId(source.id.0.clone())),
            cancel: &self.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap()
        .capture
    }

    fn generation(&self) -> (PathBuf, persistence_source::store::SourceGenerationManifest) {
        let native =
            persistence_source::runtime::open_source_read_only(self.root.path(), &self.source.id.0)
                .unwrap()
                .catalog_handle(&self.source.id.0)
                .unwrap();
        (
            native.source_root().to_path_buf(),
            native
                .verified_catalog_manifest(&self.source.id.0, &self.cancel)
                .unwrap(),
        )
    }
}

#[test]
#[ignore = "requires FORENSICS_BITLOCKER_PRIVATE_LIUYANG_E01 and FORENSICS_BITLOCKER_PRIVATE_LIUYANG_RECOVERY_PASSWORD"]
fn unlocked_ntfs_catalog_uses_common_activity_new_generation_and_preserves_receipts() {
    let mut fixture = Fixture::new();
    let independent = fixture.independent_capture();
    let request = fixture.request(vec![independent]);
    let owner = fixture.running(&request);
    let original = fixture.generation();
    let report = fixture.resume(&request, &owner, &fixture.capabilities());
    assert_eq!(report.activities.len(), 3);
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(
        report.target_results[0].status,
        domain::structure::TargetStatus::Verified
    );
    let (work_key, result) = report
        .native_results
        .iter()
        .find_map(|(key, result)| {
            if let NativeActivityResult::UnlockedCatalog(result) = result {
                Some((key, result))
            } else {
                None
            }
        })
        .unwrap();
    assert!(result.catalog.counts.files > 0);
    assert!(result.catalog.counts.directories > 0);
    assert_ne!(fixture.generation().0, original.0);
    result
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .unwrap();
    let prior = persistence_source::runtime::ReadOnlyStorageRuntime::open(&original.0)
        .unwrap()
        .source();
    assert_eq!(
        prior
            .verified_catalog_manifest(&fixture.source.id.0, &fixture.cancel)
            .unwrap(),
        original.1
    );
    let encoded = serde_json::to_string(result).unwrap();
    assert_eq!(
        serde_json::from_str::<UnlockedCatalogResult>(&encoded).unwrap(),
        **result
    );
    for forbidden in [
        "passphrase",
        "password",
        "vmk",
        "fvek",
        "keyBlob",
        "sourcePath",
    ] {
        assert!(!encoded.contains(forbidden));
    }
    let stored = report
        .activities
        .iter()
        .find(|activity| &activity.work_key == work_key)
        .unwrap();
    let receipt = stored.output_receipt.clone();
    let ordinary = crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary();
    let unavailable = fixture.resume(&request, &owner, &ordinary);
    let missing = TargetFailure::MissingEvidence {
        requirement: EvidenceRequirement::DecryptionMaterial,
    };
    assert_eq!(
        unavailable.unavailable_activities.get(work_key),
        Some(&missing)
    );
    assert!(!unavailable.native_results.contains_key(work_key));
    assert_eq!(unavailable.target_results, report.target_results);
    let historical = unavailable
        .activities
        .iter()
        .find(|activity| &activity.work_key == work_key)
        .unwrap();
    assert_eq!(historical.state, ActivityState::Succeeded);
    assert_eq!(historical.output_receipt, receipt);
    let restored = fixture.resume(&request, &owner, &fixture.capabilities());
    assert!(restored.native_results.contains_key(work_key));
    assert!(restored.unavailable_activities.is_empty());
    let updated = fixture.generation();
    let (_, state) = fixture.execute_common();
    assert_eq!(
        state,
        if result.source_complete() {
            RunState::Succeeded
        } else {
            RunState::Partial
        }
    );
    let replayed = import_core::catalog::published_bitlocker_catalog(
        &fixture.connection,
        fixture.root.path(),
        &fixture.identity,
        &fixture.cancel,
    )
    .unwrap()
    .unwrap();
    assert_eq!(replayed.publication, result.catalog.publication);
    assert_eq!(fixture.generation(), updated);
    let mut changed = result.clone();
    changed.catalog.counts.files += 1;
    assert!(matches!(
        changed.validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel),
        Err(structure_runtime::structure_runtime::RuntimeError::InvalidOutput),
    ));
    fixture
        .registry
        .invalidate_partition(&fixture.case.0, &fixture.source.id.0, 5)
        .unwrap();
    let revoked = fixture.resume(&request, &owner, &fixture.capabilities());
    assert_eq!(revoked.unavailable_activities.get(work_key), Some(&missing));
    assert!(!revoked.native_results.contains_key(work_key));
    assert_eq!(revoked.target_results, report.target_results);
    assert!(revoked.native_results.values().any(|native| {
        native.source_capture().source.source_id != fixture.identity.capture.source.source_id
    }));
    fixture
        .connection
        .with_immediate_tx(|transaction| {
            let repository = StructureRunRepo::new(transaction);
            repository.record_activity_unavailability_in_transaction(&owner, work_key, &missing)?;
            for result in &revoked.target_results {
                repository.record_target_in_transaction(&owner, result)?;
            }
            repository.transition_in_transaction(&owner, RunState::Running, RunState::Partial)
        })
        .unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repository
            .activity_unavailability(&owner.key, &owner.attempt_id, work_key)
            .unwrap(),
        Some(missing),
    );
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Partial
    );
    let (locked_owner, state) = fixture.execute_common();
    assert_eq!(state, RunState::Failed);
    let locked = StructureRunRepo::new(&fixture.connection)
        .list_activities(
            &locked_owner.key,
            &locked_owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest::default(),
        )
        .unwrap();
    assert_eq!(locked.entries.len(), 1);
    assert_eq!(
        locked.entries[0].registration.activity.failure,
        Some(TargetFailure::MissingEvidence {
            requirement: EvidenceRequirement::DecryptionMaterial,
        })
    );
    assert_eq!(fixture.generation(), updated);
}
