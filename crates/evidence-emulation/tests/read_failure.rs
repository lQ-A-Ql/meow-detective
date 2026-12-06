use std::{fs::OpenOptions, io::ErrorKind, path::PathBuf};

use evidence_block::{BlockDeviceError, EvidenceImageKind};
use evidence_emulation::{CowDisk, CowDiskConfig, EmulationError, NtfsBootDisk, ParentIdentity};
use sha2::{Digest, Sha256};

#[test]
fn truncated_parent_after_cached_clusters_clears_the_entire_cow_read() {
    let directory = workspace();
    let path = directory.path().join("evidence.raw");
    let original = vec![0x39; 64 * 1024];
    std::fs::write(&path, &original).unwrap();
    let parent = evidence_block::open_block_provider(&path, EvidenceImageKind::Raw).unwrap();
    let identity = ParentIdentity::new(parent.len(), Sha256::digest(&original).into()).unwrap();
    let disk = CowDisk::create(
        &directory.path().join("overlay.cow"),
        parent,
        identity,
        CowDiskConfig {
            cluster_size: 4096,
            ..CowDiskConfig::default()
        },
    )
    .unwrap();
    let mut initial = [0; 4096];
    disk.read_exact_at(0, &mut initial).unwrap();
    assert_eq!(initial, [0x39; 4096]);
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(16 * 1024)
        .unwrap();
    let mut bytes = vec![0xa5; 20 * 1024];
    let error = disk.read_exact_at(0, &mut bytes).unwrap_err();
    assert!(matches!(
        error,
        EmulationError::ParentRead(BlockDeviceError::Io(error))
            if error.kind() == ErrorKind::UnexpectedEof
    ));
    assert!(bytes.iter().all(|byte| *byte == 0));
}

#[test]
fn truncated_parent_clears_the_generated_ntfs_prefix_and_volume_output() {
    let directory = workspace();
    let path = directory.path().join("volume.raw");
    let mut original = vec![0x39; 65 * 512];
    original[..512].fill(0);
    original[3..11].copy_from_slice(b"NTFS    ");
    original[11..13].copy_from_slice(&512u16.to_le_bytes());
    original[13] = 8;
    original[40..48].copy_from_slice(&64u64.to_le_bytes());
    original[510..512].copy_from_slice(&[0x55, 0xaa]);
    let backup = original[..512].to_vec();
    original[64 * 512..].copy_from_slice(&backup);
    std::fs::write(&path, &original).unwrap();
    let parent = evidence_block::open_block_provider(&path, EvidenceImageKind::Raw).unwrap();
    let disk = NtfsBootDisk::new(parent, original.len() as u64, 0x12345678).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(512)
        .unwrap();
    let mut bytes = vec![0xa5; evidence_emulation::NTFS_GUEST_VOLUME_OFFSET as usize + 1024];
    let error = evidence_block::BlockProvider::read_exact_at(&disk, 0, &mut bytes).unwrap_err();
    assert!(matches!(
        error,
        BlockDeviceError::Io(error) if error.kind() == ErrorKind::UnexpectedEof
    ));
    assert!(bytes.iter().all(|byte| *byte == 0));
}

fn workspace() -> tempfile::TempDir {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/emulation-read-failure");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}
