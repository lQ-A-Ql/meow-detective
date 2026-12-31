use std::{fs::File, io::Read, path::PathBuf};

use domain::{
    structure::{
        AcquisitionId, SourceCaptureRef, StructureBootstrapResult, StructureBootstrapSourceKind,
        StructureImportAnalysisMode, StructureImportOptions, StructureInputRef, StructureIntakeRef,
        StructureSourceImportOptions, StructureSubmission,
    },
    DataSourceId, DataSourceKind, DataSourcePlatform,
};
use structure_runtime::structure_runtime::NativeCatalogInput;

use crate::{catalog_fixture::Fixture, discovery_fixture};

pub fn inputs(fixture: &mut Fixture) -> Vec<NativeCatalogInput> {
    (0..3)
        .map(|index| {
            let path = discovery_fixture::image(
                fixture,
                &format!("ceph-rbd-native/osd-{index}.raw.gz"),
                &format!("osd-{index}.raw"),
            );
            linux_input(fixture, &path)
        })
        .collect()
}

pub fn linux_input(fixture: &mut Fixture, path: &std::path::Path) -> NativeCatalogInput {
    let mut config = import_core::pipeline::prepare_import_source_config(
        path.to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
    )
    .unwrap();
    let capture = freeze_linux(fixture, path, config.kind.clone());
    let source = persistence_sqlite::repositories::DataSourceRepo::new(&fixture.connection)
        .find_by_case(&fixture.case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id.0 == capture.source.source_id)
        .unwrap();
    assert_eq!(
        source.provenance.canonical_source_path,
        Some(path.canonicalize().unwrap())
    );
    config.existing_data_source_id = Some(source.id);
    NativeCatalogInput {
        capture,
        import_config: config,
        job_id: fixture.job_id.clone(),
        max_import_workers: None,
    }
}

fn freeze_linux(
    fixture: &mut Fixture,
    path: &std::path::Path,
    kind: DataSourceKind,
) -> SourceCaptureRef {
    use structure_runtime::intake::execute_structure_intake;
    use structure_runtime::intake::prepare_structure_intake;
    use structure_runtime::intake::PrepareStructureIntake;
    use structure_runtime::intake::StructureIntakeExecution;
    let source_kind = match kind {
        DataSourceKind::Raw => StructureBootstrapSourceKind::RawFile,
        DataSourceKind::E01 => StructureBootstrapSourceKind::E01File,
        _ => panic!("Ceph acceptance requires a RAW or E01 source"),
    };
    let input = StructureIntakeRef {
        case_id: fixture.case_id.0.clone(),
        ticket_id: uuid::Uuid::new_v4().to_string(),
        source_id: uuid::Uuid::new_v4().to_string(),
        acquisition_id: AcquisitionId(uuid::Uuid::new_v4().to_string()),
    };
    let request = fixture.request(vec![]);
    let submission = StructureSubmission {
        case_id: fixture.case_id.0.clone(),
        inputs: vec![StructureInputRef::Intake {
            intake: input.clone(),
        }],
        targets: vec![],
        version_selection: request.version_selection,
        goals: request.goals,
        analysis_profiles: request.analysis_profiles,
        resource_policy: request.resource_policy,
        adapter_hints: request.adapter_hints,
        import_options: Some(StructureImportOptions {
            sources: vec![StructureSourceImportOptions {
                source_id: input.source_id.clone(),
                source_kind: kind,
                platform: DataSourcePlatform::Linux,
                profile: None,
                import_set: None,
            }],
            analysis_mode: StructureImportAnalysisMode::MetadataOnly,
            max_import_workers: None,
            max_analysis_workers: None,
        }),
    };
    let definition = prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &input,
        source_kind,
        source_path: path,
    })
    .unwrap();
    let result = execute_structure_intake(StructureIntakeExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        definition: &definition,
        owner_id: "native-ceph-intake",
        cancel: &fixture.cancel,
        deadline_unix_ms: None,
        validate_publication: None,
    })
    .unwrap();
    let StructureBootstrapResult::Observed { receipt } = result else {
        panic!("native disk source observation")
    };
    receipt.capture
}

pub fn image_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/ceph-rbd-native/image.raw.gz");
    let mut bytes = vec![];
    flate2::read::GzDecoder::new(File::open(path).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(
        infrastructure::hashing::sha256_bytes(&bytes),
        "0c1c9ce10993379574737bf7d8bb3e302ccf5bf5912fcc04bd32b8cbe5bbf8bf"
    );
    bytes
}

pub fn verify_cached_versions(fixture: &Fixture, capture: &SourceCaptureRef, expected: &[u8]) {
    use domain::structure::{NativeObjectReadState, NativeReadObservation};
    use std::io::{Seek, SeekFrom};
    let log = source_kernel::source_runtime::native_observation_log().unwrap();
    let scope = source_kernel::source_runtime::SourceReadScope::acquire(
        fixture.root.path(),
        &capture.source,
    )
    .unwrap();
    let mut reader = evidence_access::source_runtime::build_derived_rbd_runtime_bound(
        &fixture.connection,
        fixture.root.path(),
        scope,
        Some(log.clone()),
    )
    .unwrap()
    .open_reader()
    .unwrap();
    let offsets = expected
        .as_chunks::<4096>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, bytes)| bytes.iter().any(|byte| *byte != 0))
        .take(140)
        .map(|(index, _)| index * 4096)
        .collect::<Vec<_>>();
    assert_eq!(offsets.len(), 140);
    let mut buffer = [0; 4096];
    for offset in &offsets {
        reader.seek(SeekFrom::Start(*offset as u64)).unwrap();
        reader.read_exact(&mut buffer).unwrap();
        assert_eq!(buffer, expected[*offset..*offset + 4096]);
        log.take().unwrap();
    }
    reader.seek(SeekFrom::Start(offsets[0] as u64)).unwrap();
    reader.read_exact(&mut buffer).unwrap();
    assert_eq!(buffer, expected[offsets[0]..offsets[0] + 4096]);
    let reads = log.take().unwrap();
    assert!(reads.iter().all(|read| matches!(read,
        NativeReadObservation::RbdObject { state: NativeObjectReadState::CacheReuse, object_versions, .. }
        if object_versions.len() == 3)));
    assert!(!reads.is_empty());
}

pub fn verify_unsupported_contexts(fixture: &Fixture, inputs: &[SourceCaptureRef]) {
    use ceph_reconstruction::ceph_reconstruction::{
        open_rbd_head_image, RbdImageError, RbdReadError, SourceDbRadosObjectProvider,
    };
    let inputs = source_reconstruction::derived_source_service::load_rbd_inputs(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &inputs
            .iter()
            .map(|input| DataSourceId(input.source.source_id.clone()))
            .collect::<Vec<_>>(),
        None,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(inputs.descriptors.len(), 1);
    for index in 0..3 {
        let mut descriptor = inputs.descriptors[0].clone();
        match index {
            0 => descriptor.context.has_parent = true,
            1 => descriptor.context.snapshot_id = Some(1),
            2 => descriptor.context.encrypted = true,
            _ => unreachable!(),
        }
        let provider = SourceDbRadosObjectProvider::new_with_policy(
            inputs.replicas.clone(),
            descriptor.metadata.data_pool_id,
            vec![],
            ceph_reconstruction::ceph_reconstruction::RbdReplicaPolicy::trusted_pool(
                descriptor.metadata.data_pool_id,
                3,
                2,
                "osdmap:epoch-17",
                Some(17),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        let error = open_rbd_head_image(&descriptor, Box::new(provider))
            .err()
            .unwrap();
        assert!(matches!(
            (index, error),
            (
                0,
                RbdImageError::Open {
                    source: RbdReadError::ParentCloneUnsupported,
                    ..
                }
            ) | (
                1,
                RbdImageError::Open {
                    source: RbdReadError::SnapshotUnsupported,
                    ..
                }
            ) | (
                2,
                RbdImageError::Open {
                    source: RbdReadError::EncryptionUnsupported,
                    ..
                }
            )
        ));
    }
}

pub fn verify_lineage_change(fixture: &Fixture, capture: &SourceCaptureRef) {
    use persistence_sqlite::repositories::CephRbdLineageRepo;
    let repo = CephRbdLineageRepo::new(&fixture.connection);
    let original = repo
        .find_by_data_source(&capture.source.source_id)
        .unwrap()
        .unwrap();
    let mut changed = original.clone();
    changed.lineage.object_prefix.push_str(".changed");
    repo.replace_aggregate(&changed).unwrap();
    let error = evidence_access::source_runtime::build_derived_rbd_runtime(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &DataSourceId(capture.source.source_id.clone()),
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("differs from lineage"));
    repo.replace_aggregate(&original).unwrap();
}

pub fn verify_corrupt_native_data(
    fixture: &Fixture,
    capture: &SourceCaptureRef,
    expected: &[u8],
    devices: &[(
        domain::structure::SourceRevisionRef,
        domain::structure::ByteRange,
    )],
) {
    use std::io::{Seek, SeekFrom, Write};
    let oracle = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/btrfs-pool/oracle.bin"),
    )
    .unwrap();
    let logical = expected
        .windows(64)
        .position(|bytes| bytes == &oracle[..64])
        .unwrap();
    let sources = persistence_sqlite::repositories::DataSourceRepo::new(&fixture.connection);
    let mut chosen = None;
    for (source, range) in devices {
        let path = PathBuf::from(
            sources
                .source_path(&DataSourceId(source.source_id.clone()))
                .unwrap(),
        );
        let mut file = File::open(&path).unwrap();
        file.seek(SeekFrom::Start(range.start())).unwrap();
        let mut bytes = vec![0; range.length() as usize];
        file.read_exact(&mut bytes).unwrap();
        if let Some(position) = bytes.windows(64).position(|bytes| bytes == &oracle[..64]) {
            chosen = Some((path, range.start() + position as u64));
            break;
        }
    }
    let (path, physical) = chosen.expect("actual Ceph leaf range containing the authored oracle");
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(physical)).unwrap();
    file.write_all(&[oracle[0] ^ 0xff]).unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    let log = source_kernel::source_runtime::native_observation_log().unwrap();
    let scope = source_kernel::source_runtime::SourceReadScope::acquire(
        fixture.root.path(),
        &capture.source,
    )
    .unwrap();
    let mut reader = evidence_access::source_runtime::build_derived_rbd_runtime_bound(
        &fixture.connection,
        fixture.root.path(),
        scope,
        Some(log),
    )
    .unwrap()
    .open_reader()
    .unwrap();
    reader.seek(SeekFrom::Start(logical as u64)).unwrap();
    let mut output = [0xa5; 64];
    let error = reader.read_exact(&mut output).unwrap_err();
    assert!(error.to_string().contains("checksum mismatch"), "{error}");
    assert_eq!(output, [0; 64]);
}
