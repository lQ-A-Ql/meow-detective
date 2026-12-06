use std::{fs::OpenOptions, io::ErrorKind, path::PathBuf};

use evidence_block::{BlockDeviceError, BlockProvider, EvidenceReaderBlockProvider};
use evidence_core::RawImageReader;

#[test]
fn truncated_real_file_clears_a_partially_read_provider_output() {
    let workspace =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/block-reader-failure");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let path = directory.path().join("evidence.raw");
    std::fs::write(&path, vec![0x39; 1024]).unwrap();
    let provider = EvidenceReaderBlockProvider::new(RawImageReader::open(&path).unwrap());
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(512)
        .unwrap();
    let mut bytes = [0xa5; 1024];
    let error = provider.read_exact_at(0, &mut bytes).unwrap_err();
    assert!(matches!(
        error,
        BlockDeviceError::Io(error) if error.kind() == ErrorKind::UnexpectedEof
    ));
    assert_eq!(bytes, [0; 1024]);
}
