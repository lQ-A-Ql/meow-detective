use super::{encode_hex, EmulationProvenance, ProvenanceGuest, ProvenanceIds, SessionWorkspace};

use crate::tests::emulation_registered_source as registered_source;

fn workspace() -> tempfile::TempDir {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/emulation-workspace");
    std::fs::create_dir_all(&directory).unwrap();
    tempfile::tempdir_in(directory).unwrap()
}

#[test]
fn session_workspace_contains_only_derived_paths() {
    let case = workspace();
    let workspace = SessionWorkspace::create(
        case.path(),
        "emulation-00000000-0000-4000-8000-000000000000",
    )
    .unwrap();

    assert!(workspace
        .root()
        .starts_with(case.path().canonicalize().unwrap()));
    assert!(workspace.mount_point().is_dir());
    assert!(!workspace.overlay_path().exists());
    workspace.write_vmdk("descriptor").unwrap();
    assert!(workspace.write_vmdk("replacement").is_err());
}

#[test]
fn provenance_hex_encoding_is_lowercase_and_exact() {
    assert_eq!(encode_hex(&[0x00, 0xab, 0xff]), "00abff");
    let _ = std::mem::size_of::<EmulationProvenance<'_>>();
}

#[test]
fn provenance_records_the_selected_disk_adapter_and_reason() {
    let source = registered_source::RegisteredSource::new(&vec![0xab; 4096]);
    let resources = source.resources(false);
    let value = EmulationProvenance::new(
        ProvenanceIds {
            session_id: "session",
            case_id: &source.active.meta.id.0,
            data_source_id: &source.source.id.0,
        },
        &resources,
        ProvenanceGuest {
            firmware: evidence_emulation::VmwareFirmware::Efi,
            options: evidence_emulation::VmOptions::default(),
            disk_adapter: evidence_emulation::VmdkAdapter::Ide,
            disk_adapter_reason: "initramfs contains ata_piix; selected IDE",
            maintenance_media: false,
            derived_ntfs: None,
        },
        None,
    )
    .unwrap();
    let json = serde_json::to_value(value).unwrap();
    assert_eq!(json["diskAdapter"], "ide");
    assert_eq!(
        json["diskAdapterReason"],
        "initramfs contains ata_piix; selected IDE"
    );
    assert!(json.get("derivedNtfs").is_none());
    assert_eq!(
        json["sourceBinding"]["capture"]["source"],
        serde_json::to_value(&source.reference).unwrap()
    );
    assert_eq!(json["sourceLogicalLength"], 4096);
    assert!(json.get("dependencyIds").is_none());
}

#[test]
fn derived_provenance_distinguishes_source_identity_selected_volume_and_guest_view() {
    let mut bytes = vec![0; 128 * 512];
    bytes[3..11].copy_from_slice(b"NTFS    ");
    bytes[11..13].copy_from_slice(&512u16.to_le_bytes());
    bytes[13] = 8;
    bytes[28..32].copy_from_slice(&649216u32.to_le_bytes());
    bytes[40..48].copy_from_slice(&64u64.to_le_bytes());
    bytes[48..56].copy_from_slice(&2u64.to_le_bytes());
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    let backup = bytes[..512].to_vec();
    bytes[64 * 512..65 * 512].copy_from_slice(&backup);
    let source = registered_source::RegisteredSource::new(&bytes);
    let resources = source.resources(true);
    let parent = resources.single_parent().unwrap();
    let derived = parent.derived_ntfs.as_ref().unwrap();
    let json = serde_json::to_value(
        EmulationProvenance::new(
            ProvenanceIds {
                session_id: "session",
                case_id: &source.active.meta.id.0,
                data_source_id: &source.source.id.0,
            },
            &resources,
            ProvenanceGuest {
                firmware: evidence_emulation::VmwareFirmware::Bios,
                options: evidence_emulation::VmOptions::default(),
                disk_adapter: evidence_emulation::VmdkAdapter::Ide,
                disk_adapter_reason: "Windows recovery",
                maintenance_media: true,
                derived_ntfs: Some(derived),
            },
            None,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(json["schemaVersion"], 5);
    assert_eq!(json["sourceIdentityScope"], "sourceReadScope");
    assert_eq!(
        json["sourceIdentitySha256"],
        resources.binding().scope_fingerprint()
    );
    assert_eq!(json["sourceLogicalLength"], bytes.len() as u64);
    assert_eq!(
        json["sourceBinding"]["capture"]["source"],
        serde_json::to_value(&source.reference).unwrap()
    );
    assert_eq!(json["logicalLength"], derived.guest_disk_bytes);
    let selection = &json["derivedNtfs"];
    assert_eq!(selection["sourceMediaBytes"], derived.source_media_bytes);
    assert_eq!(selection["sourceVolumeBytes"], derived.source_volume_bytes);
    assert_eq!(selection["guestPartitionOffset"], 1_048_576);
    assert_eq!(selection["sourceHiddenSectors"], 649216);
    assert_eq!(selection["guestHiddenSectors"], 2048);
    assert_eq!(selection["bootRepairRequired"], true);
    assert_eq!(
        selection["generatedMbrSha256"],
        derived.generated_mbr_sha256
    );
}

#[test]
fn session_workspace_rejects_non_uuid_directory_names() {
    let case = workspace();
    assert!(SessionWorkspace::create(case.path(), "emulation-..\\escape").is_err());
    assert!(SessionWorkspace::create(case.path(), "unscoped-session").is_err());
}

#[test]
fn remove_best_effort_deletes_the_session_directory() {
    let case = workspace();
    let workspace = SessionWorkspace::create(
        case.path(),
        "emulation-00000000-0000-4000-8000-000000000000",
    )
    .unwrap();
    workspace.write_vmdk("descriptor").unwrap();
    let root = workspace.root().to_path_buf();
    let base = root.parent().unwrap().to_path_buf();

    workspace.remove_best_effort();

    assert!(!root.exists());
    assert!(base.is_dir());
}
