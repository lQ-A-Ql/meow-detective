use std::path::PathBuf;

use domain::structure::{SourceRevisionContent, StorageObjectVersion};
use evidence_access::{
    btrfs_pool,
    lvm::{lvm_volume_fingerprint, read_lvm_descriptor},
    mdraid::{mdraid_array_fingerprint, read_mdraid_descriptor},
    source_runtime::{collection_input::CollectionInput, content::SourceContent},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const MD: &str = "de9e930edf5b26407b563e078d8c2400-0d919fe0d6b019902b50af3c63ff0d2f3bfce6ff3d216994d83e1ae4e96f2e0e.json";
const LVM: &str = "2fec1e8242f43726416c7e1c0c47ac6b3e24a4716acccada5536c835ca9d06a9.json";
const BTRFS: &str = "88dd124a6d58655d5234141de5fa0921717670f41e8fcd84126a96171e21a7f7.json";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/legacy_native_descriptors")
        .join(name)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LegacyIdentity {
    version: StorageObjectVersion,
    revision: SourceRevisionContent,
}

fn assert_binding(name: &str, mapping_sha256: &str) {
    let original: LegacyIdentity =
        serde_json::from_slice(&std::fs::read(fixture(name)).unwrap()).unwrap();
    assert_eq!(original.version.mapping_sha256, mapping_sha256);
    assert_eq!(
        original.revision.metadata_identity.as_deref(),
        Some(original.version.id.0.as_str())
    );
    let version = original.version;
    let reconstructed = StorageObjectVersion::new(
        version.native_object_id.clone(),
        version.acquisition_ids.clone(),
        version.owner_source_id.clone(),
        version.derived_source_id.clone(),
        version.adapter_version.clone(),
        version.policy_version.clone(),
        mapping_sha256.to_owned(),
        version.parent_source_revisions.clone(),
        version.native_versions.clone(),
        version.consistency,
        version.version_kind,
    )
    .unwrap();
    assert_eq!(reconstructed, version);
    assert_eq!(
        original.revision.metadata_identity,
        Some(reconstructed.id.0)
    );
}

#[test]
fn original_md_lvm_and_btrfs_descriptor_bytes_preserve_stored_mapping_and_metadata_identity() {
    let md_bytes = std::fs::read(fixture(MD)).unwrap();
    assert_eq!(
        hex::encode(Sha256::digest(&md_bytes)),
        "5de0851ad59cc27e89807ce5471332ce770dc89147a0d8e886f1234fbd7ebcdf"
    );
    let md = read_mdraid_descriptor(&fixture(MD)).unwrap();
    let md_mapping = mdraid_array_fingerprint(&md).unwrap();
    assert_eq!(
        md_mapping,
        "0d919fe0d6b019902b50af3c63ff0d2f3bfce6ff3d216994d83e1ae4e96f2e0e"
    );
    assert_eq!(serde_json::to_vec_pretty(&md).unwrap(), md_bytes);
    assert_binding("md-identity.json", &md_mapping);
    let lvm_bytes = std::fs::read(fixture(LVM)).unwrap();
    assert_eq!(
        hex::encode(Sha256::digest(&lvm_bytes)),
        "bf5aed376ea4b3d08c613294517a139f00ca14a7f51c2ba615a6fceee2aad43e"
    );
    let lvm = read_lvm_descriptor(&fixture(LVM)).unwrap();
    let lvm_mapping = lvm_volume_fingerprint(&lvm).unwrap();
    assert_eq!(
        lvm_mapping,
        "2fec1e8242f43726416c7e1c0c47ac6b3e24a4716acccada5536c835ca9d06a9"
    );
    assert_eq!(serde_json::to_vec_pretty(&lvm).unwrap(), lvm_bytes);
    assert_binding("lvm-identity.json", &lvm_mapping);
    let btrfs_bytes = std::fs::read(fixture(BTRFS)).unwrap();
    assert_eq!(
        hex::encode(Sha256::digest(&btrfs_bytes)),
        "b7d349c2c0bf14f848a2a2fe80932d7ccf7cd1bddefe603f51f0e526330d5ab0"
    );
    let btrfs = btrfs_pool::read_descriptor(&fixture(BTRFS)).unwrap();
    let btrfs_mapping = btrfs.fingerprint().unwrap();
    assert_eq!(
        btrfs_mapping,
        "88dd124a6d58655d5234141de5fa0921717670f41e8fcd84126a96171e21a7f7"
    );
    assert_eq!(serde_json::to_vec_pretty(&btrfs).unwrap(), btrfs_bytes);
    assert_binding("btrfs-identity.json", &btrfs_mapping);
}

#[test]
fn original_physical_input_shape_and_manifest_digest_are_unchanged() {
    let descriptor: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture(MD)).unwrap()).unwrap();
    let original = descriptor["sourceContent"][0].clone();
    let content: SourceContent = serde_json::from_value(original.clone()).unwrap();
    let input: CollectionInput = serde_json::from_value(original.clone()).unwrap();
    assert!(matches!(&input, CollectionInput::PhysicalManifest(_)));
    assert_eq!(
        serde_json::to_vec(&input).unwrap(),
        serde_json::to_vec(&content).unwrap()
    );
    assert_eq!(serde_json::to_value(&input).unwrap(), original);
    assert_eq!(
        input.identity_sha256().unwrap(),
        hex::encode(Sha256::digest(serde_json::to_vec(&content).unwrap()))
    );
}

#[test]
fn malformed_or_mixed_input_identities_cannot_be_deserialized_as_physical_content() {
    let descriptor: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture(MD)).unwrap()).unwrap();
    let original = &descriptor["sourceContent"][0];
    for field in ["sourcePath", "sourceKind", "logicalSha256", "chunkSha256"] {
        let mut input = original.clone();
        input.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<CollectionInput>(input).is_err());
    }
    let mut invalid = original.clone();
    invalid["chunkSha256"][0] = "malformed".into();
    assert!(serde_json::from_value::<CollectionInput>(invalid).is_err());
    for marker in ["mapped_version_v1", "unrecognized"] {
        let mut mixed = original.clone();
        mixed["identityKind"] = marker.into();
        assert!(serde_json::from_value::<CollectionInput>(mixed).is_err());
    }
    let mut mixed = original.clone();
    mixed["capture"] = serde_json::json!({
        "source": {"caseId": "case", "sourceId": "source", "revision": 1},
        "acquisitionId": "acquisition"
    });
    assert!(serde_json::from_value::<CollectionInput>(mixed).is_err());
    let wrapped = serde_json::json!({"kind": "physical_manifest", "identity": original});
    assert!(serde_json::from_value::<CollectionInput>(wrapped).is_err());
}
