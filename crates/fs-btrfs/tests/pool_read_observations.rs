use std::{fs::File, io::Read, path::PathBuf};

use evidence_core::{FileSystemReader, RawImageReader};
use fs_btrfs::BtrfsReader;

#[test]
fn native_dup_preserves_checksum_validation_and_stripe_boundary_bytes() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-pool");
    let workspace =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces/btrfs-dup");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::tempdir_in(workspace).unwrap();
    let path = root.path().join("member.raw");
    std::io::copy(
        &mut flate2::read::GzDecoder::new(File::open(fixtures.join("dup/member.raw.gz")).unwrap()),
        &mut File::create(&path).unwrap(),
    )
    .unwrap();
    let expected = std::fs::read(fixtures.join("oracle.bin")).unwrap();
    let (filesystem, identity) =
        BtrfsReader::open_pool(vec![(Box::new(RawImageReader::open(&path).unwrap()), 0)]).unwrap();
    assert_eq!(identity.profiles, ["dup"]);
    let mut actual = vec![];
    filesystem
        .open_file("evidence.bin")
        .unwrap()
        .read_to_end(&mut actual)
        .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        filesystem
            .read_file_range("evidence.bin", 65530, 128)
            .unwrap(),
        expected[65530..65658]
    );
}
