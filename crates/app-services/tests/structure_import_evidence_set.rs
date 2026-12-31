#[path = "support/registered_block_verification.rs"]
mod registered_verification;
#[path = "support/structure_import_evidence_set.rs"]
mod support;

use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
};

use domain::{
    structure::{CapabilityKind, MdMetadataVersion, NativeVersion},
    DataSourceKind,
};
use evidence_access::source_runtime::CollectionInput;
use evidence_access::storage_pools::MdRaidMemberOrigin;
use sha2::{Digest, Sha256};
use structure_runtime::structure_runtime::DerivedPublicationResult;
use structure_runtime::structure_runtime::NativeObservationKind;
use structure_runtime::structure_runtime::NativeStoragePlan;

use support::ImportedSet;

#[test]
fn unified_evidence_set_imports_cross_pv_lvm_md_ext4_with_native_oracles() {
    let imported = ImportedSet::execute("lvm-native/mdraid-cross-pv-ext4", "pv");
    let derived = imported.derived(DataSourceKind::MdRaid);
    imported.assert_parents(derived, &imported.physical);
    let NativeStoragePlan::Md(plan) = &derived.plan.plan else {
        panic!("the production MD source must retain its native MD plan");
    };
    let geometry: serde_json::Value =
        serde_json::from_reader(File::open(imported.fixture.join("geometry.json")).unwrap())
            .unwrap();
    assert_eq!(derived.logical_size, geometry["md_bytes"].as_u64().unwrap());
    assert_eq!(plan.members.len(), 2);
    assert_eq!(plan.source_content.len(), 2);
    assert_eq!(plan.level, 0);
    assert_eq!(
        u64::from(plan.chunk_sectors) * 512,
        geometry["md_chunk_bytes"].as_u64().unwrap()
    );
    assert_eq!(
        derived.version.native_versions,
        vec![NativeVersion::Md {
            metadata_version: MdMetadataVersion::V1_2,
            events: 0,
        }]
    );
    assert!(
        std::fs::read_to_string(imported.fixture.join("member-0.examine.txt"))
            .unwrap()
            .lines()
            .any(|line| line.trim() == "Events : 0")
    );

    let vgs: serde_json::Value =
        serde_json::from_reader(File::open(imported.fixture.join("vgs.json")).unwrap()).unwrap();
    let vg = &vgs["report"][0]["vg"][0];
    let lvs: serde_json::Value =
        serde_json::from_reader(File::open(imported.fixture.join("lvs.json")).unwrap()).unwrap();
    let pvs: serde_json::Value =
        serde_json::from_reader(File::open(imported.fixture.join("pvs.json")).unwrap()).unwrap();
    let expected_pvs = pvs["report"][0]["pv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pv| pv["pv_uuid"].as_str().unwrap().replace('-', ""))
        .collect::<BTreeSet<_>>();
    let (collection_record, collection) = imported.collection_for(derived);
    assert_eq!(collection.kind, NativeObservationKind::Collection);
    assert_eq!(
        collection_record.definition.work.adapter_id,
        "native-collection"
    );
    ImportedSet::assert_same_revisions(
        &collection
            .inputs
            .iter()
            .map(|input| input.capture.source.clone())
            .collect::<Vec<_>>(),
        &imported.physical,
    );
    let snapshot = collection.collection_snapshot().unwrap();
    assert_eq!(snapshot.observations.len(), imported.physical.len());
    assert!(snapshot.observations.iter().flatten().any(|observation| {
        matches!(
            &observation.version,
            NativeVersion::LvmCommitted { vg_uuid, seqno }
                if vg_uuid.replace('-', "") == vg["vg_uuid"].as_str().unwrap().replace('-', "")
                    && *seqno == vg["vg_seqno"].as_str().unwrap().parse::<u64>().unwrap()
        )
    }));
    let expected_paths = imported
        .plan
        .members
        .iter()
        .map(|member| member.source_path.canonicalize().unwrap())
        .collect::<BTreeSet<_>>();
    for member in &plan.members {
        let MdRaidMemberOrigin::Lvm {
            vg_uuid,
            lv_uuid,
            lv_name,
            identity,
            ..
        } = &member.origin
        else {
            panic!("both native MD members must retain their LVM origin");
        };
        assert_eq!(
            vg_uuid.replace('-', ""),
            vg["vg_uuid"].as_str().unwrap().replace('-', "")
        );
        assert_eq!(identity.vg_uuid.replace('-', ""), vg_uuid.replace('-', ""));
        assert_eq!(identity.lv_uuid.replace('-', ""), lv_uuid.replace('-', ""));
        assert_eq!(identity.pv_sources.len(), 2);
        assert_eq!(
            identity
                .pv_sources
                .iter()
                .map(|source| source.pv_uuid.replace('-', ""))
                .collect::<BTreeSet<_>>(),
            expected_pvs
        );
        assert_eq!(
            identity
                .pv_sources
                .iter()
                .map(|source| std::path::Path::new(&source.source_path)
                    .canonicalize()
                    .unwrap())
                .collect::<BTreeSet<_>>(),
            expected_paths
        );
        let segments = lvs["report"][0]["seg"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|segment| segment["lv_name"].as_str() == Some(lv_name.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(segments.len(), 2);
        for segment in &segments {
            assert_eq!(
                lv_uuid.replace('-', ""),
                segment["lv_uuid"].as_str().unwrap().replace('-', "")
            );
            assert_eq!(segment["segtype"], "linear");
        }
        assert_eq!(segments[0]["seg_start"], "0");
        assert_eq!(
            segments[1]["seg_start"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap(),
            geometry["member_segment_boundary_bytes"].as_u64().unwrap()
        );
    }
    imported.assert_physical_image_oracle();
    assert_md_device(
        &imported,
        derived,
        "md-readback.sha256",
        "md-readback.raw",
        Some("md-readback.raw.gz"),
    );
    let mut reader =
        evidence_access::storage_pools::open_mdraid_reader(plan, &imported.cancel).unwrap();
    reader
        .seek(SeekFrom::Start(
            geometry["md_boundary_range"]["start"].as_u64().unwrap(),
        ))
        .unwrap();
    let mut boundary = vec![0; geometry["md_boundary_range"]["length"].as_u64().unwrap() as usize];
    reader.read_exact(&mut boundary).unwrap();
    assert_eq!(
        boundary,
        std::fs::read(imported.fixture.join("md-boundary.bin")).unwrap()
    );
    drop(reader);
    let file = imported.evidence_file(&derived.capture);
    let bytes = imported.read_complete_file(&file);
    assert_eq!(
        bytes.len() as u64,
        geometry["evidence_bytes"].as_u64().unwrap()
    );
    assert_eq!(file.size, Some(bytes.len() as u64));
    let digest = hex::encode(Sha256::digest(&bytes));
    imported.assert_digest_oracle("files.sha256", "evidence.bin", &digest);
    imported.assert_digest_oracle("evidence-readback.sha256", "evidence-readback.bin", &digest);
    imported.assert_file_range(&file, 8_388_593, &bytes[8_388_593..8_388_640]);
    imported.assert_file_range(&file, 14_680_049, &bytes[14_680_049..14_680_096]);
}

#[test]
fn unified_evidence_set_rediscovers_lvm_from_published_md_blocks_with_native_oracles() {
    let imported = ImportedSet::execute("storage-combinations/md-lvm-ext4", "member");
    let md = imported.derived(DataSourceKind::MdRaid);
    imported.assert_parents(md, &imported.physical);
    assert_md_device(
        &imported,
        md,
        "logical.sha256",
        "/dev/md/forensic-s06-431",
        None,
    );
    let NativeStoragePlan::Md(md_plan) = &md.plan.plan else {
        panic!("the production MD source must retain its native MD plan");
    };
    assert_eq!(md_plan.members.len(), 2);
    assert!(std::fs::read_to_string(imported.fixture.join("md.env"))
        .unwrap()
        .lines()
        .any(|line| line == "MD_METADATA=1.2"));
    assert!(md_plan
        .members
        .iter()
        .all(|member| matches!(member.origin, MdRaidMemberOrigin::Direct { .. })));
    assert_eq!(
        md.version.native_versions,
        vec![evidence_access::storage_pools::mdraid_native_version(
            &md_plan.members[0].superblock
        )]
    );
    assert!(matches!(
        md.version.native_versions.as_slice(),
        [NativeVersion::Md {
            metadata_version: MdMetadataVersion::V1_2,
            ..
        }]
    ));
    let lv = imported.derived(DataSourceKind::LvmLogicalVolume);
    imported.assert_parents(lv, std::slice::from_ref(&md.capture.source));
    let NativeStoragePlan::Lvm(lv_plan) = &lv.plan.plan else {
        panic!("the production LV source must retain its native LVM plan");
    };
    assert_eq!(lv_plan.sources.len(), 1);
    assert_eq!(lv_plan.sources[0].source_kind, DataSourceKind::MdRaid);
    let native_lvs: serde_json::Value =
        serde_json::from_reader(File::open(imported.fixture.join("lvs.json")).unwrap()).unwrap();
    let native_lv = &native_lvs["report"][0]["lv"][0];
    assert_eq!(lv_plan.lv_name, native_lv["lv_name"].as_str().unwrap());
    assert_eq!(
        lv_plan.lv_uuid.replace('-', ""),
        native_lv["lv_uuid"].as_str().unwrap().replace('-', "")
    );
    assert_eq!(native_lv["segtype"], "linear");
    assert_eq!(lv.logical_size, 64 * 1024 * 1024);
    assert_eq!(
        lv.version.native_versions,
        vec![NativeVersion::LvmCommitted {
            vg_uuid: lv_plan.vg_uuid.clone(),
            seqno: lv_plan.vg_seqno,
        }]
    );

    let (probe_record, probe) = imported.probe_for(&md.capture);
    assert_eq!(
        probe_record.definition.work.adapter_id,
        "native-probe-derived"
    );
    assert_eq!(probe.inputs.len(), 1);
    assert_eq!(probe.inputs[0].capability.kind, CapabilityKind::BlockRange);
    let input: CollectionInput =
        serde_json::from_value(probe.probe["collectionInput"].clone()).unwrap();
    let CollectionInput::MappedVersion(mapped) = &input else {
        panic!("the MD probe must consume the published mapped block version");
    };
    assert_eq!(mapped.capture, md.capture);
    assert_eq!(mapped.version, md.version);
    let mut expected_dependencies = imported.physical.clone();
    expected_dependencies.push(md.capture.source.clone());
    ImportedSet::assert_same_revisions(&mapped.dependency_revisions, &expected_dependencies);
    assert_eq!(lv_plan.sources[0].content, input);
    let mapped_receipt: domain::structure::VerificationReceipt =
        serde_json::from_value(probe.probe["mappedReadReceipt"].clone()).unwrap();
    mapped_receipt.validate().unwrap();
    assert_eq!(mapped_receipt.source_revision, md.capture.source);
    ImportedSet::assert_same_revisions(
        &mapped_receipt.dependency_revisions,
        &expected_dependencies,
    );
    assert!(probe
        .observations
        .iter()
        .any(|observation| lv.version.native_versions.contains(&observation.version)));
    let (collection_record, collection) = imported.collection_for(lv);
    assert_eq!(collection.inputs.len(), 1);
    assert_eq!(collection.inputs[0].capture, md.capture);
    assert!(collection_record
        .definition
        .dependencies
        .contains(&probe_record.definition.key().unwrap()));
    let member_capability = probe_record
        .capabilities
        .iter()
        .find(|entry| entry.capability.kind == CapabilityKind::MemberMetadata)
        .unwrap();
    assert_eq!(lv.plan.parents[0].capability, member_capability.capability);
    for parent in &expected_dependencies {
        assert!(imported
            .derived_record(lv)
            .receipt
            .dependency_revisions
            .contains(parent));
    }
    let file = imported.evidence_file(&lv.capture);
    let actual = imported.read_complete_file(&file);
    let expected = std::fs::read(ImportedSet::public_fixtures().join("mdraid/oracle.bin")).unwrap();
    assert_eq!(actual, expected);
    imported.assert_digest_oracle(
        "files.sha256",
        "evidence.bin",
        &hex::encode(Sha256::digest(&actual)),
    );
    imported.assert_file_range(&file, 65_530, &expected[65_530..65_557]);
}

fn assert_md_device(
    imported: &ImportedSet,
    derived: &DerivedPublicationResult,
    digest_file: &str,
    native_name: &str,
    readback: Option<&str>,
) {
    let NativeStoragePlan::Md(plan) = &derived.plan.plan else {
        panic!("the complete MD oracle requires the production MD plan");
    };
    let source = persistence_sqlite::repositories::DataSourceRepo::new(&imported.case.connection)
        .find_by_case(&imported.case.case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id.0 == derived.capture.source.source_id)
        .unwrap();
    assert_eq!(
        evidence_access::storage_pools::read_mdraid_descriptor(&source.source_path).unwrap(),
        *plan
    );
    let mut reader =
        evidence_access::storage_pools::open_mdraid_reader(plan, &imported.cancel).unwrap();
    assert_eq!(reader.logical_size(), derived.logical_size);
    let mut expected = readback
        .map(|name| flate2::read::GzDecoder::new(File::open(imported.fixture.join(name)).unwrap()));
    let mut digest = Sha256::new();
    let mut actual_bytes = vec![0; 1024 * 1024];
    let mut expected_bytes = vec![0; actual_bytes.len()];
    let mut position = 0;
    loop {
        let count = reader.read(&mut actual_bytes).unwrap();
        if count == 0 {
            break;
        }
        if let Some(expected) = &mut expected {
            expected.read_exact(&mut expected_bytes[..count]).unwrap();
            assert_eq!(
                actual_bytes[..count],
                expected_bytes[..count],
                "native MD readback differs at logical byte {position}"
            );
        }
        digest.update(&actual_bytes[..count]);
        position += count as u64;
    }
    assert_eq!(position, derived.logical_size);
    if let Some(expected) = &mut expected {
        assert_eq!(expected.read(&mut expected_bytes[..1]).unwrap(), 0);
    }
    imported.assert_digest_oracle(digest_file, native_name, &hex::encode(digest.finalize()));
}
