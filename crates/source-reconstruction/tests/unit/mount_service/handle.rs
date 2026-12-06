#[path = "registered_case.rs"]
mod registered_case;

use std::{
    io::Write,
    sync::{Arc, Mutex},
};

use evidence_core::filesystem::archive::ArchiveFsReader;
use evidence_mount::MountFileHandle;
use registered_case::RegisteredCase;

use super::{FilesystemRangeHandle, SharedFilesystem, READ_AHEAD_BYTES};

fn handle(fixture: &RegisteredCase, size: usize) -> FilesystemRangeHandle {
    let filesystem: SharedFilesystem = Arc::new(Mutex::new(Box::new(
        ArchiveFsReader::open(&fixture.source.source_path, "registered-source").unwrap(),
    )));
    let scope = crate::mount_service::service::catalog_scope(
        &fixture.connection,
        fixture.root.path(),
        &fixture.reference,
    )
    .unwrap();
    FilesystemRangeHandle::new(
        filesystem,
        vec!["evidence.raw.decompressed".into()],
        size as u64,
        scope,
    )
}

fn registered_archive(bytes: &[u8]) -> RegisteredCase {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    RegisteredCase::new(&encoder.finish().unwrap())
}

#[test]
fn cached_and_sequential_reads_use_the_registered_file() {
    let bytes = (0..READ_AHEAD_BYTES * 2)
        .map(|value| (value % 251) as u8)
        .collect::<Vec<_>>();
    let fixture = registered_archive(&bytes);
    let mut handle = handle(&fixture, bytes.len());
    assert_eq!(handle.read_at(0, 4).unwrap(), bytes[..4]);
    assert_eq!(handle.read_at(0, 4).unwrap(), bytes[..4]);
    assert_eq!(handle.read_at(4, 4).unwrap(), bytes[4..8]);
    assert_eq!(
        handle.read_window.as_ref().unwrap().data.len(),
        READ_AHEAD_BYTES
    );
    assert_eq!(handle.read_at(8, 4).unwrap(), bytes[8..12]);
}

#[test]
fn cached_reads_reject_a_replaced_revision() {
    let fixture = registered_archive(&vec![0x13; 1024]);
    let mut handle = handle(&fixture, 1024);
    assert_eq!(handle.read_at(0, 4).unwrap(), [0x13; 4]);
    fixture.replace_revision();
    assert!(handle.read_at(0, 4).is_err());
}

#[test]
fn random_reads_and_range_limits_are_preserved() {
    let bytes = (0..1024)
        .map(|value| (value % 251) as u8)
        .collect::<Vec<_>>();
    let fixture = registered_archive(&bytes);
    let mut handle = handle(&fixture, bytes.len());
    assert_eq!(handle.read_at(500, 8).unwrap(), bytes[500..508]);
    assert_eq!(handle.read_at(100, 8).unwrap(), bytes[100..108]);
    assert_eq!(handle.read_window.as_ref().unwrap().data.len(), 8);
    assert!(handle.read_at(1025, 1).is_err());
    assert!(handle.read_at(1024, 1).unwrap().is_empty());
}
