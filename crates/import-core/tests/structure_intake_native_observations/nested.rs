use domain::{DataSource, DataSourceId, DataSourceProvenance};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::nested_evidence_repo::{
    NestedEvidenceRepo, NestedRangeLocator,
};

use super::*;

fn prepare_nested(
    fixture: &mut Fixture,
) -> (StructureBootstrapDefinition, SourceCaptureRef, PathBuf) {
    let path = fixture.root.path().join("nested-parent");
    std::fs::create_dir(&path).unwrap();
    let logical = testing::builders::ext4::minimal_ext4_image();
    let mut vhd = logical.clone();
    let mut footer = [0u8; 512];
    footer[..8].copy_from_slice(b"conectix");
    footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    footer[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    footer[40..48].copy_from_slice(&(logical.len() as u64).to_be_bytes());
    footer[48..56].copy_from_slice(&(logical.len() as u64).to_be_bytes());
    footer[60..64].copy_from_slice(&2u32.to_be_bytes());
    let sum: u32 = footer.iter().map(|byte| u32::from(*byte)).sum();
    footer[64..68].copy_from_slice(&(!sum).to_be_bytes());
    vhd.extend_from_slice(&footer);
    let vhd_path = path.join("child.vhd");
    std::fs::write(&vhd_path, &vhd).unwrap();
    let parent = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let (_, catalog) = fixture.complete(&parent);
    let parent_id = DataSourceId(parent.input.source_id.clone());
    let control = persistence_source::control::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &parent_id,
    )
    .unwrap();
    let entry = FileRepo::new(&control)
        .find_by_partition_and_path(&parent_id, 0, "child.vhd")
        .unwrap()
        .unwrap();
    let global = persistence_source::control::encode_source_scoped_id(&parent_id, &entry.id.0);
    let identity = evidence_access::digest_service::identity::snapshot(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case,
        &evidence_access::digest_service::DigestTarget {
            data_source_id: Some(&parent_id.0),
            file_id: Some(&global),
            partition_index: None,
        },
    )
    .unwrap();
    let id = DataSourceId(uuid::Uuid::new_v4().to_string());
    let source = DataSource {
        id: id.clone(),
        name: "Registered fixed VHD range".into(),
        kind: DataSourceKind::NestedRange,
        source_path: PathBuf::from(&id.0),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&fixture.connection)
        .insert_with_storage(
            &fixture.case,
            &source,
            &persistence_source::control::source_storage(
                &id.0,
                Some("linux"),
                Some("nested_range".into()),
            ),
        )
        .unwrap();
    NestedEvidenceRepo::new(&fixture.connection)
        .insert_range(
            &id,
            &NestedRangeLocator {
                parent_id,
                file_id: entry.id,
                revision: identity.revision,
                length: logical.len() as u64,
            },
        )
        .unwrap();
    SourceRevisionRepo::new(&fixture.connection)
        .bind_inputs(
            &fixture.case.0,
            &id.0,
            std::slice::from_ref(&catalog.capture.source),
        )
        .unwrap();
    let input = StructureIntakeRef {
        case_id: fixture.case.0.clone(),
        ticket_id: uuid::Uuid::new_v4().to_string(),
        source_id: id.0,
        acquisition_id: AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap(),
    };
    let definition = fixture.prepare_input(
        &source.source_path,
        StructureBootstrapSourceKind::NestedRange,
        DataSourcePlatform::Linux,
        input,
    );
    (definition, catalog.capture, vhd_path)
}

#[test]
fn registered_nested_range_observes_the_native_parent_file_reader_and_exact_parent_revision() {
    let mut fixture = Fixture::new();
    let (definition, parent, _) = prepare_nested(&mut fixture);
    let (result, catalog) = fixture.complete(&definition);
    assert_native_observation(&fixture, &definition, &result, &catalog);
    let StructureBootstrapResult::Observed { receipt } = result else {
        unreachable!()
    };
    assert!(receipt.content.logical_size > 0);
    assert_eq!(
        receipt.content.metadata_identity.as_ref().unwrap().len(),
        64
    );
    assert!(catalog.counts.files > 0);
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .inputs(&fixture.case.0, &definition.input.source_id)
            .unwrap(),
        vec![parent.source],
    );
}

#[test]
fn a_changed_parent_file_cannot_be_admitted_through_a_registered_nested_range() {
    let mut fixture = Fixture::new();
    let (definition, _, path) = prepare_nested(&mut fixture);
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(b"changed parent")
        .unwrap();
    assert!(begin_structure_intake_observation(fixture.execution(&definition)).is_err());
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case.0, &definition.input.source_id)
        .is_err());
}
