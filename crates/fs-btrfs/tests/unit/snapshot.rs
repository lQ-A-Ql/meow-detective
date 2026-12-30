use super::*;

fn file(inode: u64, size: u64) -> SnapshotFile {
    SnapshotFile {
        inode,
        mode: 0o100644,
        size,
    }
}

#[test]
fn ordinary_subvolumes_are_excluded_from_snapshot_comparisons() {
    let mut subvolume = Subvolume {
        id: 257,
        parent: 5,
        name: b"home".to_vec(),
        path: "home".into(),
        bytenr: 4096,
        generation: 12,
        last_snapshot: 11,
        read_only: true,
        is_snapshot: false,
    };
    assert!(snapshot(subvolume.clone()).is_none());
    subvolume.is_snapshot = true;
    assert_eq!(snapshot(subvolume).unwrap().id, 257);
}

#[test]
fn compares_each_path_once_and_keeps_the_snapshot_inode() {
    let prior = Files::from([
        ("/missing".into(), file(10, 5)),
        ("/changed".into(), file(20, 12)),
        ("/diff".into(), file(30, 8)),
        ("/same".into(), file(40, 1)),
    ]);
    let current = Files::from([
        ("/changed".into(), file(21, 0)),
        ("/diff".into(), file(30, 8)),
        ("/same".into(), file(40, 1)),
        ("/added".into(), file(50, 10)),
    ]);
    let next = Files::from([("/same".into(), file(40, 1))]);
    let changes = compare_files(prior, &current, Some((259, &next)));
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].1, file(20, 12));
    assert_eq!(changes[0].2, SnapshotChange::Resized { current_size: 0 });
    assert_eq!(
        changes[1].2,
        SnapshotChange::MissingFromSnapshot { other_id: 259 }
    );
    assert_eq!(changes[2].2, SnapshotChange::MissingFromCurrent);
    assert!(compare_files(next, &current, None).is_empty());
}

#[test]
fn committed_tree_reads_the_public_btrfs_volume() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-pool/dup/member.raw.gz");
    let mut image = tempfile::NamedTempFile::new().unwrap();
    std::io::copy(
        &mut flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()),
        &mut image,
    )
    .unwrap();
    let raw = evidence_core::RawImageReader::open(image.path()).unwrap();
    let fs = BtrfsReader::open(Box::new(raw), 0).unwrap();
    let current = tree_files(&fs.filesystem).unwrap();
    let evidence = &current["/evidence.bin"];
    assert!(evidence.inode > 0);
    assert_eq!(evidence.size, 524288);
    let result = fs.inspect_snapshots().unwrap();
    assert!(result.trees.is_empty());
    assert_eq!(result.fsid, hex::encode(fs.filesystem.superblock().fsid));
}
