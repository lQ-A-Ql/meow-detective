use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::{
        ActivityState, RunOwner, RunState, SnapshotAnalysisReceipt, SourceCaptureRef,
        SourceRevisionRef, StructureSubmission,
    },
    CaseId, DataSourceId, DataSourceKind, FileEntry,
};
use import_core::catalog::CatalogNamespaceLocator;
use import_core::processing::ImportAnalysisMode;
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, AnalysisResultRef, AnalysisResultScope,
};
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_reconstruction::cluster_service::{
    plan_linux_evidence_set_import, LinuxEvidenceSetImportPlan,
};
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::CapabilityEntry;
use structure_runtime::structure_runtime::DerivedPublicationResult;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeCatalogPublication;
use structure_runtime::structure_runtime::NativeObservationKind;
use structure_runtime::structure_runtime::NativeObservationResult;
use structure_runtime::structure_runtime::NativeStoragePlan;

fn init_tracing() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .with_env_filter("off,structure_runtime=error")
            .try_init()
            .expect("evidence-set import tracing");
    });
}

pub struct Fixture {
    pub connection: persistence_sqlite::CaseWriteSession,
    pub root: PathBuf,
    pub case_id: CaseId,
    _workspace: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-structure-evidence-set");
        std::fs::create_dir_all(&scratch).unwrap();
        let workspace = tempfile::tempdir_in(scratch).unwrap();
        let active =
            app_services::cases::create_case(workspace.path(), "Native evidence set import", None)
                .unwrap();
        let connection =
            persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
        Self {
            connection,
            root: active.case_root.clone(),
            case_id: active.meta.id.clone(),
            _workspace: workspace,
        }
    }
}

pub struct NativeRecord {
    pub definition: ActivityDefinition,
    pub result: NativeActivityResult,
    pub receipt: SnapshotAnalysisReceipt,
    pub capabilities: Vec<CapabilityEntry>,
}

pub struct ImportedSet {
    pub case: Fixture,
    pub fixture: PathBuf,
    pub plan: LinuxEvidenceSetImportPlan,
    pub cancel: Arc<AtomicBool>,
    pub physical: Vec<SourceRevisionRef>,
    records: Vec<NativeRecord>,
}

impl ImportedSet {
    pub fn public_fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small")
    }

    pub fn execute(profile: &str, prefix: &str) -> Self {
        init_tracing();
        let mut case = Fixture::new();
        let fixture = Self::public_fixtures().join(profile);
        let input = case.root.join("images");
        std::fs::create_dir(&input).unwrap();
        for index in 0..2 {
            std::io::copy(
                &mut flate2::read::GzDecoder::new(
                    File::open(fixture.join(format!("{prefix}-{index}.raw.gz"))).unwrap(),
                ),
                &mut File::create_new(input.join(format!("{prefix}-{index}.raw"))).unwrap(),
            )
            .unwrap();
        }
        let plan = plan_linux_evidence_set_import(&input, Some(profile.into())).unwrap();
        assert_eq!(plan.members.len(), 2);
        assert!(plan.skipped_entries.is_empty());
        let sources = plan.member_import_configs().unwrap();
        assert_eq!(sources.len(), 2);
        let job = JobRepo::new(&case.connection)
            .create(&case.case_id.0, "Import native evidence set")
            .unwrap();
        JobRepo::new(&case.connection).start(&job).unwrap();
        let created = submit_structure_import(StructureImportRequest {
            connection: &mut case.connection,
            case_root: &case.root,
            case_id: &case.case_id,
            job_id: &job,
            client_request_key: job.0.as_str(),
            sources,
            evidence_set: Some(&plan),
            max_import_workers: None,
            max_analysis_workers: None,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap();
        assert!(created.created);
        let submission: StructureSubmission =
            serde_json::from_value(created.run.registration.request.payload.clone()).unwrap();
        assert_eq!(submission.inputs.len(), 2);
        assert_eq!(
            submission.resource_policy.bytes,
            source_kernel::resources::process_resource_policy().root_bytes
        );
        assert_eq!(
            submission.resource_policy.cpu as usize,
            source_kernel::resources::default_cpu_budget()
        );
        assert_eq!(submission.resource_policy.readers, u32::MAX);
        assert_eq!(submission.resource_policy.handles, u32::MAX);
        assert_eq!(submission.resource_policy.io_domains, u32::MAX);
        assert_eq!(submission.resource_policy.active_work_items, 128);
        assert_eq!(submission.resource_policy.page_rows, 512);
        assert_eq!(submission.resource_policy.page_bytes, 4 * 1024 * 1024);
        let options = submission.import_options.as_ref().unwrap();
        assert_eq!(options.sources.len(), 2);
        assert_eq!(options.max_import_workers, None);
        assert_eq!(options.max_analysis_workers, None);
        let cancel = Arc::new(AtomicBool::new(false));
        let owner = &created.run.registration.owner;
        let state = execute_structure_run(StructureRunExecution {
            connection: &mut case.connection,
            case_root: &case.root,
            active_case_id: &case.case_id,
            owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap_or_else(|error| {
            panic!(
                "{profile}: {error:?}; activities: {:#?}",
                diagnostics(&case, owner)
            );
        });
        for source in &options.sources {
            let member = source.import_set.as_ref().unwrap();
            assert_eq!(
                LinuxImportSetRepo::new(&case.connection)
                    .find_member_source_id(&submission.case_id, &member.id, member.index)
                    .unwrap()
                    .as_deref(),
                Some(source.source_id.as_str())
            );
        }
        publish_import_outcome(&mut case.connection, &case.root, owner, state).unwrap_or_else(
            |error| {
                panic!(
                    "{profile}: {error:?}; activities: {:#?}",
                    diagnostics(&case, owner)
                )
            },
        );
        assert_eq!(
            state,
            RunState::Succeeded,
            "{profile}: goals: {:?}; activities: {:#?}",
            StructureRunRepo::new(&case.connection)
                .goal_results(&owner.key, &owner.attempt_id)
                .unwrap(),
            diagnostics(&case, owner)
        );
        let stored_run = StructureRunRepo::new(&case.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        assert_eq!(&stored_run.registration.owner, owner);
        assert_eq!(stored_run.state, RunState::Succeeded);
        let outcome = JobRepo::new(&case.connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap();
        assert_eq!(outcome.status, "completed");
        assert_eq!(outcome.failed_count, 0);
        assert!(!outcome.partial);
        let activities = activities(&case, owner);
        assert!(!activities.is_empty());
        for row in &activities {
            assert_eq!(row.registration.activity.state, ActivityState::Succeeded);
            assert!(row.registration.activity.failure.is_none());
            assert!(StructureRunRepo::new(&case.connection)
                .activity_unavailability(
                    &owner.key,
                    &owner.attempt_id,
                    &row.registration.activity.work_key,
                )
                .unwrap()
                .is_none());
        }
        source_reconstruction::cluster_service::validate_linux_evidence_set_manifest(
            &case.root,
            &plan.import_set_id,
        )
        .unwrap();
        let physical = physical_members(&case, &plan);
        let records = native_records(&case, owner, activities);
        Self {
            case,
            fixture,
            plan,
            cancel,
            physical,
            records,
        }
    }

    pub fn derived(&self, kind: DataSourceKind) -> &DerivedPublicationResult {
        let sources = DataSourceRepo::new(&self.case.connection);
        let matching = self
            .records
            .iter()
            .filter_map(|record| match &record.result {
                NativeActivityResult::Derived(result)
                    if sources
                        .source_kind(&DataSourceId(result.capture.source.source_id.clone()))
                        .unwrap()
                        == kind =>
                {
                    Some(result)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let [result] = matching.as_slice() else {
            panic!(
                "expected one production {kind:?} publication, found {}",
                matching.len()
            );
        };
        result
    }

    pub fn derived_record(&self, derived: &DerivedPublicationResult) -> &NativeRecord {
        self.records
            .iter()
            .find(|record| {
                matches!(&record.result, NativeActivityResult::Derived(result)
                    if result.capture == derived.capture)
            })
            .unwrap()
    }

    pub fn collection_for(
        &self,
        derived: &DerivedPublicationResult,
    ) -> (&NativeRecord, &NativeObservationResult) {
        let producer = self.derived_record(derived);
        self.records
            .iter()
            .find_map(|record| match &record.result {
                NativeActivityResult::Observation(result)
                    if result.kind == NativeObservationKind::Collection
                        && result.plans.contains(&derived.plan)
                        && producer
                            .definition
                            .dependencies
                            .contains(&record.definition.key().unwrap()) =>
                {
                    Some((record, result))
                }
                _ => None,
            })
            .expect("the materialization must depend on its production collection activity")
    }

    pub fn probe_for(
        &self,
        capture: &SourceCaptureRef,
    ) -> (&NativeRecord, &NativeObservationResult) {
        let matching = self
            .records
            .iter()
            .filter_map(|record| match &record.result {
                NativeActivityResult::Observation(result)
                    if result.kind == NativeObservationKind::Probe
                        && result.capture == *capture =>
                {
                    Some((record, result))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let [result] = matching.as_slice() else {
            panic!(
                "expected one native probe for the published source, found {}",
                matching.len()
            );
        };
        *result
    }

    pub fn assert_same_revisions(actual: &[SourceRevisionRef], expected: &[SourceRevisionRef]) {
        let keys = |references: &[SourceRevisionRef]| {
            references
                .iter()
                .map(|reference| {
                    (
                        reference.case_id.clone(),
                        reference.source_id.clone(),
                        reference.revision,
                    )
                })
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(actual.len(), expected.len());
        assert_eq!(keys(actual), keys(expected));
        assert_eq!(keys(actual).len(), actual.len());
    }

    pub fn assert_parents(
        &self,
        derived: &DerivedPublicationResult,
        expected: &[SourceRevisionRef],
    ) {
        let revisions = SourceRevisionRepo::new(&self.case.connection);
        let reference = &derived.capture.source;
        revisions.require_current(reference).unwrap();
        let (current, content) = revisions
            .current(&reference.case_id, &reference.source_id)
            .unwrap();
        assert_eq!(&current, reference);
        assert_eq!(content.logical_size, derived.logical_size);
        assert_eq!(content.acquisition_id, derived.capture.acquisition_id);
        assert_eq!(
            content.metadata_identity.as_deref(),
            Some(derived.version.id.0.as_str())
        );
        assert_eq!(
            StorageObjectRepo::new(&self.case.connection)
                .version_for_source(&reference.case_id, &reference.source_id)
                .unwrap()
                .as_ref(),
            Some(&derived.version)
        );
        Self::assert_same_revisions(&derived.version.parent_source_revisions, expected);
        Self::assert_same_revisions(
            &revisions
                .inputs(&reference.case_id, &reference.source_id)
                .unwrap(),
            expected,
        );
        Self::assert_same_revisions(
            &derived
                .plan
                .parents
                .iter()
                .map(|input| input.capture.source.clone())
                .collect::<Vec<_>>(),
            expected,
        );
        assert_eq!(
            derived.version.acquisition_ids,
            revisions.acquisition_ids(expected).unwrap()
        );
        for parent in &derived.plan.parents {
            revisions.require_current(&parent.capture.source).unwrap();
            assert_eq!(
                revisions
                    .find_revision(&parent.capture.source)
                    .unwrap()
                    .unwrap()
                    .acquisition_id,
                parent.capture.acquisition_id
            );
            assert!(self
                .derived_record(derived)
                .receipt
                .dependency_revisions
                .contains(&parent.capture.source));
        }
        self.assert_derived_publication(derived);
        derived
            .validate_stored(&self.case.connection, &self.case.root, &self.cancel)
            .unwrap_or_else(|error| {
                panic!(
                    "derived source {} failed validation: {error:?}; plan: {:#?}",
                    reference.source_id, derived.plan
                )
            });
    }

    fn assert_derived_publication(&self, derived: &DerivedPublicationResult) {
        let id = DataSourceId(derived.capture.source.source_id.clone());
        let publication = CatalogPublicationRepo::new(&self.case.connection)
            .find(&id)
            .unwrap()
            .unwrap();
        assert_eq!(publication.state, "published");
        assert_eq!(
            NativeCatalogPublication::from(publication),
            derived.publication
        );
        let storage = DataSourceRepo::new(&self.case.connection)
            .find_storage(&id)
            .unwrap()
            .unwrap();
        assert_eq!(storage.platform, derived.platform);
        let native = persistence_source::runtime::open_source_read_only(&self.case.root, &id.0)
            .unwrap()
            .catalog_handle(&id.0)
            .unwrap();
        assert_eq!(
            native
                .verified_catalog_manifest(&id.0, &self.cancel)
                .unwrap(),
            derived.manifest
        );
        let path = DataSourceRepo::new(&self.case.connection)
            .source_path(&id)
            .unwrap();
        let descriptor = match &derived.plan.plan {
            NativeStoragePlan::Md(_) => NativeStoragePlan::Md(
                evidence_access::storage_pools::read_mdraid_descriptor(Path::new(&path)).unwrap(),
            ),
            NativeStoragePlan::Lvm(_) => NativeStoragePlan::Lvm(
                evidence_access::storage_pools::read_lvm_descriptor(Path::new(&path)).unwrap(),
            ),
            NativeStoragePlan::Btrfs(_) => NativeStoragePlan::Btrfs(
                evidence_access::storage_pools::read_btrfs_pool_descriptor(Path::new(&path))
                    .unwrap(),
            ),
        };
        assert_eq!(descriptor, derived.plan.plan);
        assert_eq!(
            derived.plan.fingerprint,
            derived.plan.plan.fingerprint().unwrap()
        );
        let definition = &self.derived_record(derived).definition;
        let domain::structure::ActivitySubject::InputSet { revision } = &definition.subject else {
            panic!("a derived publication must bind its complete input set");
        };
        assert_eq!(revision.members().len(), derived.plan.parents.len());
        for parent in &derived.plan.parents {
            assert!(revision.members().iter().any(|member| {
                member.capture == parent.capture && member.capability_id == parent.capability.id
            }));
        }
    }

    pub fn assert_digest_oracle(&self, filename: &str, native_name: &str, digest: &str) {
        assert_eq!(
            std::fs::read_to_string(self.fixture.join(filename))
                .unwrap()
                .trim_end(),
            format!("{digest}  {native_name}"),
            "{filename}"
        );
    }

    pub fn assert_physical_image_oracle(&self) {
        let revisions = SourceRevisionRepo::new(&self.case.connection);
        let mut actual = Vec::new();
        for (member, reference) in self.plan.members.iter().zip(&self.physical) {
            let content = revisions.find_revision(reference).unwrap().unwrap();
            let (receipt, _) = crate::registered_verification::verify_range(
                &self.case.connection,
                &self.case.root,
                reference,
                domain::structure::ByteRange::new(0, content.logical_size).unwrap(),
                false,
                self.records[0].receipt.attempt.clone(),
            );
            actual.push(format!(
                "{}  {}",
                receipt.output_sha256,
                member.source_path.file_name().unwrap().to_str().unwrap()
            ));
        }
        assert_eq!(
            std::fs::read_to_string(self.fixture.join("images.sha256"))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            actual
        );
    }

    pub fn evidence_file(&self, capture: &SourceCaptureRef) -> FileEntry {
        let matching = self
            .records
            .iter()
            .filter_map(|record| match &record.result {
                NativeActivityResult::PublishedCatalog(result) if result.capture == *capture => {
                    Some(result)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let [catalog] = matching.as_slice() else {
            panic!("the derived source must publish one runtime catalog namespace");
        };
        catalog
            .validate_stored(&self.case.connection, &self.case.root, &self.cancel)
            .unwrap();
        let entries = self.namespace_entries(&catalog.namespace);
        let files = entries
            .into_iter()
            .filter(FileEntry::is_file)
            .collect::<Vec<_>>();
        let [file] = files.as_slice() else {
            panic!("the native EXT4 namespace must contain exactly one evidence file");
        };
        assert_eq!(file.name, "evidence.bin");
        assert!(!file.deleted);
        let id = DataSourceId(capture.source.source_id.clone());
        assert_eq!(file.data_source_id, id);
        let source_conn = persistence_source::SourceReadSession::open_registered(
            &self.case.connection,
            &self.case.root,
            &id,
        )
        .unwrap();
        let partitions = evidence_access::datasource_service::PartitionQueryRepo::new(&source_conn)
            .find_by_data_source(&id.0)
            .unwrap();
        let [partition] = partitions.as_slice() else {
            panic!("the native derived source must retain its complete EXT4 partition");
        };
        assert_eq!(partition.filesystem.as_deref(), Some("Ext4"));
        let control = persistence_source::SourceReadSession::open_registered(
            &self.case.connection,
            &self.case.root,
            &id,
        )
        .unwrap();
        let indexed = persistence_source::repositories::FileRepo::new(&control)
            .find_by_partition_and_path(&id, partition.partition_index as usize, "evidence.bin")
            .unwrap()
            .unwrap();
        assert_eq!(file.id, indexed.id);
        file.clone()
    }

    fn namespace_entries(&self, locator: &CatalogNamespaceLocator) -> Vec<FileEntry> {
        let mut namespace = locator.open(&self.case.root).unwrap();
        let mut cursor = None;
        let mut entries = Vec::new();
        let mut ids = BTreeSet::new();
        loop {
            let page = namespace.page(cursor.as_deref()).unwrap();
            assert_eq!(page.snapshot_id, locator.snapshot_id);
            assert_eq!(page.query_blake3, locator.query_blake3);
            assert_eq!(page.first_ordinal, entries.len() as u64);
            for entry in &page.entries {
                assert_eq!(entry.data_source_id.0, locator.source.source_id);
                assert!(ids.insert(entry.id.0.clone()));
            }
            entries.extend(page.entries);
            cursor = page.next_cursor;
            if cursor.is_none() {
                assert!(page.eof_witness.is_some());
                break;
            }
        }
        namespace.validate_current().unwrap();
        let completed = self
            .records
            .iter()
            .filter_map(|record| match &record.result {
                NativeActivityResult::Namespace(result)
                    if result.capture.source == locator.source =>
                {
                    Some(result)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            !completed.is_empty(),
            "the run must publish namespace completion"
        );
        for result in completed {
            result
                .validate_stored(&self.case.connection, &self.case.root, &self.cancel)
                .unwrap();
            assert!(result.checkpoint.eof);
            assert_eq!(
                result.coverage.verified_objects().unwrap(),
                entries.len() as u64
            );
        }
        entries
    }

    pub fn read_complete_file(&self, file: &FileEntry) -> Vec<u8> {
        let reference =
            persistence_sqlite::repositories::SourceRevisionRepo::new(&self.case.connection)
                .current(&self.case.case_id.0, &file.data_source_id.0)
                .unwrap()
                .0;
        let scope = evidence_access::source_runtime::acquire_catalog_scope(
            &self.case.connection,
            &self.case.root,
            &reference,
        )
        .unwrap();
        let mut session =
            evidence_access::file_service::SourceReadSession::open_bound(&self.case.root, scope)
                .unwrap();
        let reader = session
            .with_context(|context| context.open_file_range_by_id(&file.id))
            .unwrap();
        let evidence_access::file_service::RangeContentReader::Seekable(mut reader) = reader else {
            panic!("the native EXT4 FileEntryId must open a seekable reader");
        };
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(file.size, Some(bytes.len() as u64));
        assert_eq!(reader.read(&mut [0]).unwrap(), 0);
        drop(reader);
        assert!(session
            .with_context(|context| {
                context.read_extraction_chunk_by_id(&file.id, bytes.len() as u64, 1)
            })
            .unwrap()
            .is_empty());
        bytes
    }

    pub fn assert_file_range(&self, file: &FileEntry, start: u64, expected: &[u8]) {
        let reference =
            persistence_sqlite::repositories::SourceRevisionRepo::new(&self.case.connection)
                .current(&self.case.case_id.0, &file.data_source_id.0)
                .unwrap()
                .0;
        let scope = evidence_access::source_runtime::acquire_catalog_scope(
            &self.case.connection,
            &self.case.root,
            &reference,
        )
        .unwrap();
        let mut session =
            evidence_access::file_service::SourceReadSession::open_bound(&self.case.root, scope)
                .unwrap();
        let actual = session
            .with_context(|context| {
                context.read_extraction_chunk_by_id(
                    &file.id,
                    start,
                    expected.len().try_into().unwrap(),
                )
            })
            .unwrap();
        assert_eq!(actual, expected);
    }
}

fn physical_members(case: &Fixture, plan: &LinuxEvidenceSetImportPlan) -> Vec<SourceRevisionRef> {
    let published = persistence_sqlite::test_fixtures::import_set_outcome(
        &case.connection,
        &case.case_id.0,
        &plan.import_set_id,
    )
    .unwrap();
    assert_eq!(published, ("ready".into(), 2, 0, None));
    let members = LinuxImportSetRepo::new(&case.connection)
        .find_members(&plan.import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    let revisions = SourceRevisionRepo::new(&case.connection);
    plan.members
        .iter()
        .zip(members)
        .map(|(planned, stored)| {
            assert_eq!(stored.member_index, planned.member_index);
            assert_eq!(
                PathBuf::from(&stored.source_path),
                planned.source_path.canonicalize().unwrap()
            );
            assert_eq!(stored.source_kind, DataSourceKind::Raw.to_string());
            assert_eq!(stored.import_state, "ready_metadata", "{stored:?}");
            assert!(stored.last_error.is_none());
            let source = stored.data_source_id.unwrap();
            let (reference, content) = revisions.current(&case.case_id.0, &source).unwrap();
            revisions.require_current(&reference).unwrap();
            assert_eq!(reference.revision, 1);
            assert!(revisions
                .inputs(&case.case_id.0, &source)
                .unwrap()
                .is_empty());
            assert_eq!(
                content.logical_size,
                std::fs::metadata(&planned.source_path).unwrap().len()
            );
            assert_eq!(
                content.logical_sha256_status,
                domain::structure::DigestVerification::Missing
            );
            assert!(content.logical_sha256.is_none());
            let (registered, _permit) = evidence_access::source_runtime::load_registered_content(
                &case.connection,
                &case.root,
                &reference,
            )
            .unwrap();
            assert_eq!(
                content.metadata_identity.as_deref(),
                Some(registered.metadata_identity().as_str())
            );
            assert_eq!(content.logical_size, registered.logical_size);
            reference
        })
        .collect()
}

fn activities(case: &Fixture, owner: &RunOwner) -> Vec<RunActivity> {
    let mut cursor = None;
    let mut activities = Vec::new();
    loop {
        let page = StructureRunRepo::new(&case.connection)
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        activities.extend(page.entries);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return activities;
        }
    }
}

fn diagnostics(case: &Fixture, owner: &RunOwner) -> Vec<serde_json::Value> {
    activities(case, owner).iter().map(|row| serde_json::json!({
        "work": row.registration.definition.get("work"),
        "subject": row.registration.definition.get("subject"),
        "state": row.registration.activity.state,
        "failure": row.registration.activity.failure,
        "unavailability": if row.registration.activity.state == ActivityState::Succeeded {
            StructureRunRepo::new(&case.connection)
                .activity_unavailability(&owner.key, &owner.attempt_id, &row.registration.activity.work_key)
                .unwrap()
        } else {
            None
        },
    })).collect()
}

fn native_records(case: &Fixture, owner: &RunOwner, rows: Vec<RunActivity>) -> Vec<NativeRecord> {
    rows.into_iter()
        .filter_map(|row| {
            let receipt_id = row.registration.activity.output_receipt.as_ref()?;
            let checkpoint = StructureRunRepo::new(&case.connection)
                .get_checkpoint(
                    &owner.key,
                    &owner.attempt_id,
                    &row.registration.activity.work_key,
                    receipt_id,
                )
                .unwrap()?;
            let kind = checkpoint.payload["nativeKind"].as_str()?;
            assert_eq!(receipt_id, &checkpoint.checkpoint_id);
            let StoredStructureReceipt::Snapshot(receipt) =
                StructureReceiptRepo::new(&case.connection)
                    .get_for_run(owner, receipt_id)
                    .unwrap()
                    .unwrap()
            else {
                panic!("a native activity must retain its original snapshot receipt");
            };
            receipt.validate().unwrap();
            assert_eq!(receipt.attempt.attempt_id, owner.attempt_id);
            assert_eq!(receipt.attempt.owner, owner.owner_id);
            let scope: AnalysisResultScope =
                serde_json::from_value(checkpoint.payload["scope"].clone()).unwrap();
            let stored = read_analysis_result_with_scope(
                &case.root,
                &receipt.source_revision,
                receipt_id,
                scope,
            )
            .unwrap();
            assert_eq!(stored.receipt, receipt);
            let reference: AnalysisResultRef =
                serde_json::from_value(checkpoint.payload["reference"].clone()).unwrap();
            assert_eq!(stored.reference, reference);
            let result: NativeActivityResult =
                serde_json::from_value(serde_json::json!({"kind": kind, "result": stored.output}))
                    .unwrap();
            assert_eq!(result.source_capture().source, receipt.source_revision);
            let definition: ActivityDefinition =
                serde_json::from_value(row.registration.definition).unwrap();
            assert_eq!(
                definition.key().unwrap(),
                row.registration.activity.work_key
            );
            Some(NativeRecord {
                definition,
                result,
                receipt,
                capabilities: serde_json::from_value(checkpoint.payload["capabilities"].clone())
                    .unwrap(),
            })
        })
        .collect()
}
