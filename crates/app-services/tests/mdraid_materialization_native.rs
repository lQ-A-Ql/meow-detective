use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use app_services::cases as case_service;
use domain::DataSourceKind;
use evidence_access::file_service;
use persistence_source::repositories::FileRepo;
use sha2::{Digest, Sha256};
use source_reconstruction::cluster_service;

#[path = "support/native_source_processing.rs"]
mod native_source_processing;
#[path = "support/registered_block_verification.rs"]
mod registered_block_verification;
#[path = "support/registered_native_mapping.rs"]
pub mod registered_native_mapping;
#[path = "support/resource_admission_log.rs"]
mod resource_admission_log;
#[path = "support/source_header.rs"]
mod source_header;

#[test]
fn native_md_ext4_catalog_publishes_and_previews_through_file_identity() {
    exercise_native_catalog("mdraid/raid0-ext4", "member", 1);
}

#[test]
fn native_multi_pv_lvm_md_ext4_catalog_publishes_and_previews_through_file_identity() {
    exercise_native_catalog("lvm-native/mdraid-ext4", "pv", 1);
}

#[test]
fn native_md_members_cross_both_pvs_and_match_the_complete_kernel_oracle() {
    exercise_native_catalog("lvm-native/mdraid-cross-pv-ext4", "pv", 2);
}

fn exercise_native_catalog(fixture: &str, member_prefix: &str, sources_per_member: usize) {
    resource_admission_log::init();
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small");
    let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces");
    std::fs::create_dir_all(&scratch).unwrap();
    let workspace = tempfile::tempdir_in(scratch).unwrap();
    let mut paths = Vec::new();
    for index in 0..2 {
        let path = workspace.path().join(format!("member-{index}.raw"));
        let compressed = File::open(
            fixtures
                .join(fixture)
                .join(format!("{member_prefix}-{index}.raw.gz")),
        )
        .unwrap();
        std::io::copy(
            &mut flate2::read::GzDecoder::new(compressed),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        paths.push(path);
    }
    let kind = DataSourceKind::Raw;
    let members = paths
        .iter()
        .map(|path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
        })
        .collect::<Vec<_>>();
    let plans = discover_mdraid_for_test(&members).unwrap();
    let shared = evidence_access::datasource_service::ImageCollectionPlan::prepare(
        &paths
            .iter()
            .map(|path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
            })
            .collect::<Vec<_>>(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let case = case_service::create_case(workspace.path(), "Native MD filesystem", None).unwrap();
    let mut connection = case.write_session().unwrap();
    let inputs = register_inputs(&*connection, &case.meta.id, &plans[0], "physical");
    persistence_sqlite::repositories::DataSourceRepo::new(&*connection)
        .insert_with_storage(
            &case.meta.id,
            &domain::DataSource {
                id: domain::DataSourceId("unrelated-same-path".into()),
                name: "Independent acquisition".into(),
                kind: plans[0].source_content[0].source_kind().clone(),
                source_path: PathBuf::from(plans[0].source_content[0].source_path()),
                imported_at: chrono::Utc::now(),
                provenance: Default::default(),
            },
            &persistence_source::control::source_storage(
                &(domain::DataSourceId("unrelated-same-path".into())).0,
                None,
                None,
            ),
        )
        .unwrap();
    assert!(matches!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &plans[0],
            &[],
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        ),
        Err(cluster_service::MdRaidPlanError::InvalidContentIdentity)
    ));
    let mut reversed_inputs = inputs.clone();
    reversed_inputs.reverse();
    assert!(matches!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &plans[0],
            &reversed_inputs,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        ),
        Err(cluster_service::MdRaidPlanError::InvalidContentIdentity)
    ));
    let repeated_inputs = vec![inputs[0].clone(); inputs.len()];
    assert!(matches!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &plans[0],
            &repeated_inputs,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        ),
        Err(cluster_service::MdRaidPlanError::InvalidContentIdentity)
    ));
    let mut foreign_inputs = inputs.clone();
    foreign_inputs[0].case_id = "foreign-case".into();
    assert!(matches!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &plans[0],
            &foreign_inputs,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        ),
        Err(cluster_service::MdRaidPlanError::InvalidContentIdentity)
    ));
    let source = cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &plans[0],
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    let repeated = cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &plans[0],
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    assert_eq!(source.id, repeated.id);
    let version = persistence_sqlite::repositories::StorageObjectRepo::new(&*connection)
        .version_for_source(&case.meta.id.0, &source.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(
        version.mapping_sha256,
        evidence_access::storage_pools::mdraid_array_fingerprint(&plans[0]).unwrap()
    );
    assert_eq!(
        version.native_versions,
        vec![domain::structure::NativeVersion::Md {
            metadata_version: domain::structure::MdMetadataVersion::V1_2,
            events: plans[0].members[0].superblock.events,
        }]
    );
    let object = persistence_sqlite::repositories::StorageObjectRepo::new(&*connection)
        .find(&version.storage_object_id)
        .unwrap()
        .unwrap();
    assert_eq!(object.object_kind, "md_raid");
    assert_eq!(
        version.acquisition_ids,
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .acquisition_ids(&version.parent_source_revisions)
            .unwrap()
    );
    let view_attempt =
        persistence_sqlite::repositories::StructureViewAttemptRepo::new(&*connection)
            .find(&case.meta.id.0, &source.id.0)
            .unwrap()
            .unwrap();
    assert_eq!(view_attempt.input_fingerprint, version.mapping_sha256);
    assert_eq!(view_attempt.generation, "source.fjall");
    assert!(!view_attempt.attempt_id.is_empty());
    assert!(!view_attempt.owner_id.is_empty());
    assert_eq!(view_attempt.receipt.len(), 64);
    let source_revision = persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &source.id.0)
        .unwrap()
        .0;
    let mapping_sha256 = registered_native_mapping::assert_md_mapping(
        &*connection,
        &version,
        &source_revision,
        &plans[0],
        sources_per_member,
    );
    if sources_per_member == 2 {
        assert_eq!(
            mapping_sha256,
            "120e0787dfd4c42c09b97c85df2ff146b37341d1cdbbd94a81d188f97ab1fb49"
        );
    }
    let attempt = domain::structure::StructureAttemptRef {
        attempt_id: "structure-attempt".into(),
        owner: "native-structure-test".into(),
    };
    let (ordinary, ordinary_stats) = registered_block_verification::verify_range(
        &*connection,
        &case.case_root,
        &source_revision,
        domain::structure::ByteRange::new(0, 4096).unwrap(),
        false,
        attempt.clone(),
    );
    assert_eq!(ordinary_stats.verified_bytes, ordinary.bytes_verified);
    for parent in &version.parent_source_revisions {
        assert!(ordinary.dependency_revisions.contains(parent));
    }
    let (_, content) = persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &source.id.0)
        .unwrap();
    let (deep, deep_stats) = registered_block_verification::verify_range(
        &*connection,
        &case.case_root,
        &source_revision,
        domain::structure::ByteRange::new(0, content.logical_size).unwrap(),
        true,
        attempt,
    );
    let input_bytes = plans[0]
        .source_content
        .iter()
        .map(|content| content.logical_size())
        .sum::<u64>();
    assert_eq!(deep_stats.verified_bytes, input_bytes + deep.bytes_verified);
    assert_eq!(deep.output_sha256, mapping_sha256);
    let discovered = evidence_access::storage_pools::discover_mdraid_from_collection(
        &shared,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(discovered.len(), 1);
    let from_collection = cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &discovered[0],
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    assert_eq!(source.id, from_collection.id);
    let reordered = evidence_access::datasource_service::ImageCollectionPlan::prepare(
        &paths
            .iter()
            .rev()
            .map(|path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
            })
            .collect::<Vec<_>>(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let reordered_plans = evidence_access::storage_pools::discover_mdraid_from_collection(
        &reordered,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(reordered_plans.len(), 1);
    assert_eq!(reordered_plans[0], discovered[0]);
    assert_eq!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &reordered_plans[0],
            &inputs,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        )
        .unwrap()
        .id,
        source.id,
    );
    let independent_inputs = register_inputs(&*connection, &case.meta.id, &plans[0], "independent");
    let independent = cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &discovered[0],
        &independent_inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    assert_ne!(source.id, independent.id);
    assert_eq!(source.source_path, independent.source_path);
    assert_eq!(
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .inputs(&case.meta.id.0, &source.id.0)
            .unwrap(),
        inputs
    );
    assert_eq!(
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .inputs(&case.meta.id.0, &independent.id.0)
            .unwrap(),
        independent_inputs
    );
    assert_eq!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &plans[0],
            &independent_inputs,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        )
        .unwrap()
        .id,
        independent.id,
    );
    let mut unregistered_inputs = inputs.clone();
    unregistered_inputs[0].source_id = "unregistered-source".into();
    assert!(cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &discovered[0],
        &unregistered_inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None
    )
    .is_err());
    assert!(matches!(
        cluster_service::materialize_mdraid_array_with_guard(
            &mut connection,
            &case.case_root,
            &domain::CaseId("foreign-case".into()),
            &discovered[0],
            &inputs,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None
        ),
        Err(cluster_service::MdRaidPlanError::InvalidContentIdentity)
    ));
    let source_connection =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &source.id)
            .unwrap();
    let native =
        persistence_source::runtime::open_source_read_only(&case.case_root, &source.id.0).unwrap();
    let partitions = native
        .partition_list_by_source(
            &native.snapshot(),
            &source.id.0,
            None,
            persistence_source::store::ScanDirection::Forward,
            10,
        )
        .unwrap();
    assert_eq!(partitions.records.len(), 1);
    assert_eq!(partitions.records[0].partition_index, 1);
    assert_eq!(partitions.records[0].filesystem.as_deref(), Some("Ext4"));
    let file = FileRepo::new(&source_connection)
        .find_by_partition_and_path(&source.id, 1, "evidence.bin")
        .unwrap()
        .unwrap();
    let expected = if sources_per_member == 2 {
        (0..786432)
            .flat_map(|index| format!("cross-pv-evidence-{index:08}\n").into_bytes())
            .collect::<Vec<_>>()
    } else {
        std::fs::read(fixtures.join("mdraid/oracle.bin")).unwrap()
    };
    let preview = source_header::read(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &source.id,
        &file.id,
        1024,
    )
    .unwrap();
    assert_eq!(preview, expected[..1024]);
    let mut file_reader =
        file_service::open_file_content_by_id(&source_connection, &file.id).unwrap();
    let mut complete = Vec::new();
    file_reader.read_to_end(&mut complete).unwrap();
    assert_eq!(complete, expected);
    if sources_per_member == 2 {
        assert_eq!(
            hex::encode(Sha256::digest(&complete)),
            "0511250ddb3c0739f369c8b318bec2a0c26707981bdd020e9f2bcde9268bb3e9"
        );
    }
    drop(file_reader);
    let independent_connection =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &independent.id)
            .unwrap();
    let independent_file = FileRepo::new(&independent_connection)
        .find_by_partition_and_path(&independent.id, 1, "evidence.bin")
        .unwrap()
        .unwrap();
    assert_ne!(file.data_source_id, independent_file.data_source_id);
    assert_eq!(
        source_header::read(
            &*connection,
            &case.case_root,
            &case.meta.id,
            &independent.id,
            &independent_file.id,
            1024
        )
        .unwrap(),
        expected[..1024],
    );
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &source.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::PreparedPublication,
    )
    .unwrap();
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &source.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::RunningExpiredPhase,
    )
    .unwrap();
    persistence_sqlite::repositories::DataSourceRepo::new(&*connection)
        .update_import_state(&source.id, "pending", None)
        .unwrap();
    cluster_service::materialize_mdraid_source_catalog(
        &mut connection,
        &case.case_root,
        &source.id,
    )
    .unwrap();
    assert_eq!(
        persistence_sqlite::repositories::CatalogPublicationRepo::new(&*connection,)
            .find(&source.id)
            .unwrap()
            .unwrap()
            .state,
        "published",
    );
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    assert!(matches!(
        cluster_service::materialize_mdraid_source_catalog_with_cancel(
            &mut connection,
            &case.case_root,
            &source.id,
            &cancelled,
        ),
        Err(cluster_service::MdRaidPlanError::Cancelled),
    ));
    native_source_processing::execute(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &source.id,
        &std::sync::Arc::new(AtomicBool::new(false)),
    );
    let processing =
        persistence_sqlite::repositories::DataSourceProcessingPhaseRepo::new(&*connection)
            .list_for_data_source(&source.id)
            .unwrap();
    assert_eq!(processing.len(), 1);
    assert!(processing
        .iter()
        .all(|phase| phase.state == persistence_sqlite::repositories::ProcessingPhaseState::Ready));
    cluster_service::materialize_mdraid_source_catalog(
        &mut connection,
        &case.case_root,
        &source.id,
    )
    .unwrap();
    let descriptor_bytes = std::fs::read(&source.source_path).unwrap();
    let original_modified = std::fs::metadata(&paths[0]).unwrap().modified().unwrap();
    let mut changed = std::fs::OpenOptions::new()
        .write(true)
        .open(&paths[0])
        .unwrap();
    changed.seek(SeekFrom::End(-1)).unwrap();
    changed.write_all(&[0x19]).unwrap();
    changed.sync_all().unwrap();
    changed
        .set_times(
            std::fs::FileTimes::new()
                .set_modified(original_modified + std::time::Duration::from_secs(2)),
        )
        .unwrap();
    drop(changed);
    assert_ne!(
        std::fs::metadata(&paths[0]).unwrap().modified().unwrap(),
        original_modified
    );
    assert!(plans[0].source_snapshot.validate().is_err());
    assert!(matches!(
        evidence_access::storage_pools::open_mdraid_reader(
            &plans[0],
            &std::sync::atomic::AtomicBool::new(false),
        ),
        Err(evidence_access::storage_pools::MdRaidPlanError::Io(_)),
    ));
    let updated = discover_mdraid_for_test(&members).unwrap();
    let old_inputs = persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
        .inputs(&case.meta.id.0, &source.id.0)
        .unwrap();
    let changed_parent = old_inputs
        .iter()
        .find(|input| {
            persistence_sqlite::repositories::DataSourceRepo::new(&*connection)
                .find_by_case(&case.meta.id)
                .unwrap()
                .iter()
                .any(|parent| {
                    parent.id.0 == input.source_id
                        && parent.source_path.canonicalize().unwrap()
                            == paths[0].canonicalize().unwrap()
                })
        })
        .unwrap();
    let (_, mut content) = persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &changed_parent.source_id)
        .unwrap();
    content.metadata_identity = Some(
        updated[0]
            .source_content
            .iter()
            .find(|content| {
                std::path::Path::new(content.source_path()) == paths[0].canonicalize().unwrap()
            })
            .unwrap()
            .physical_manifest()
            .unwrap()
            .metadata_identity(),
    );
    persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
        .bind(&case.meta.id.0, &changed_parent.source_id, &content, true)
        .unwrap();
    assert!(
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .require_current_inputs(&case.meta.id.0, &source.id.0)
            .is_err()
    );
    assert!(
        evidence_access::structure_access::plan_registered_md_mapping(
            &*connection,
            &source_revision,
            domain::structure::ByteRange::new(0, 4096).unwrap(),
            &AtomicBool::new(false),
        )
        .is_err()
    );
    persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
        .require_current_inputs(&case.meta.id.0, &independent.id.0)
        .unwrap();
    assert!(source_header::read(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &source.id,
        &file.id,
        1024
    )
    .is_err());
    assert!(cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &updated[0],
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None
    )
    .is_err());
    let replacement_inputs = inputs
        .iter()
        .map(|input| {
            persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
                .current(&case.meta.id.0, &input.source_id)
                .unwrap()
                .0
        })
        .collect::<Vec<_>>();
    let replacement = cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &updated[0],
        &replacement_inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    assert_ne!(source.id, replacement.id);
    assert_ne!(source.source_path, replacement.source_path);
    assert_eq!(
        std::fs::read(&source.source_path).unwrap(),
        descriptor_bytes
    );
    let object_repo = persistence_sqlite::repositories::StorageObjectRepo::new(&*connection);
    let original_version = object_repo
        .version_for_source(&case.meta.id.0, &source.id.0)
        .unwrap()
        .unwrap();
    let replacement_version = object_repo
        .version_for_source(&case.meta.id.0, &replacement.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(
        original_version.storage_object_id,
        replacement_version.storage_object_id
    );
    assert_ne!(original_version.id, replacement_version.id);
    assert_eq!(
        object_repo
            .versions_for_object(&case.meta.id.0, &original_version.storage_object_id)
            .unwrap()
            .len(),
        2
    );
    let (_, output_revision) =
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .current(&case.meta.id.0, &replacement.id.0)
            .unwrap();
    assert_eq!(
        output_revision.metadata_identity.as_deref(),
        Some(replacement_version.id.0.as_str())
    );
    assert_eq!(
        output_revision.metadata_identity_status,
        domain::structure::DigestVerification::Recorded
    );
    assert_eq!(
        persistence_sqlite::repositories::DataSourceRepo::new(&*connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .len(),
        8,
    );
}

fn register_inputs(
    conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_id: &domain::CaseId,
    plan: &evidence_access::storage_pools::MdRaidArrayPlan,
    acquisition: &str,
) -> Vec<domain::structure::SourceRevisionRef> {
    let mut inputs = Vec::new();
    for (index, content) in plan.source_content.iter().enumerate() {
        let content = content.physical_manifest().unwrap();
        let source = domain::DataSource {
            id: domain::DataSourceId(format!("{acquisition}-{index}")),
            name: format!("Physical {index}"),
            kind: content.source_kind.clone(),
            source_path: PathBuf::from(&content.source_path),
            imported_at: chrono::Utc::now(),
            provenance: Default::default(),
        };
        persistence_sqlite::repositories::DataSourceRepo::new(conn)
            .insert_with_storage(
                case_id,
                &source,
                &persistence_source::control::source_storage(&source.id.0, None, None),
            )
            .unwrap();
        let reference = persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
            .bind(
                &case_id.0,
                &source.id.0,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId(acquisition.to_owned()),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )
            .unwrap();
        let root = persistence_sqlite::CaseReadAccess::database_path(conn)
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let control =
            persistence_source::SourceWriteSession::open_or_create(&root, &source.id).unwrap();
        evidence_access::source_runtime::persist_registered_content(&control, &reference, content)
            .unwrap();
        inputs.push(reference);
    }
    inputs
}

fn discover_mdraid_for_test(
    sources: &[evidence_access::datasource_service::LvmDiscoverySource],
) -> Result<
    Vec<evidence_access::storage_pools::MdRaidArrayPlan>,
    evidence_access::storage_pools::MdRaidPlanError,
> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = evidence_access::datasource_service::ImageCollectionPlan::prepare(sources, &cancel)?;
    evidence_access::storage_pools::discover_mdraid_from_collection(&plan, &cancel)
}
