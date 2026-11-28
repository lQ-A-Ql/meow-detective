use super::LvmCowMapping;
use crate::emulation_cow_reader::CowDiskReader;
use evidence_core::EvidenceReader;
use evidence_emulation::{CowDisk, CowDiskConfig, ParentIdentity};
use fs_lvm::LvmPool;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};

struct Fixture {
    _root: tempfile::TempDir,
    path: PathBuf,
    disk: Arc<CowDisk>,
    pool: LvmPool,
    index: usize,
}

#[test]
fn native_cross_pv_requests_translate_and_write_only_to_the_owning_cow() {
    let fixture = fixture();
    let mapping = LvmCowMapping::new(&fixture.pool, fixture.index, Some(&fixture.disk)).unwrap();
    let logical = 63 * 1024 * 1024 - 73;
    let mut input = vec![0; 257];
    let mut reader = fixture.pool.open_volume(fixture.index).unwrap();
    reader.seek(SeekFrom::Start(logical)).unwrap();
    reader.read_exact(&mut input).unwrap();
    let replacement = input.iter().map(|byte| byte ^ 0x5a).collect::<Vec<_>>();
    let mut written = 0;
    let mut runs = Vec::new();
    while written < replacement.len() {
        let (absolute, length) = mapping
            .translate_run(
                &fixture.disk,
                logical + written as u64,
                replacement.len() - written,
            )
            .unwrap();
        let count = length as usize;
        fixture
            .disk
            .write_all_at(absolute, &replacement[written..written + count])
            .unwrap();
        runs.push((absolute, count));
        written += count;
    }
    assert_eq!(
        runs.iter().map(|(_, count)| *count).collect::<Vec<_>>(),
        vec![73, 184]
    );
    reader.seek(SeekFrom::Start(logical)).unwrap();
    let mut actual = vec![0; replacement.len()];
    reader.read_exact(&mut actual).unwrap();
    assert_eq!(actual, replacement);
    let mut parent = File::open(&fixture.path).unwrap();
    let mut consumed = 0;
    for (absolute, count) in runs {
        let mut original = vec![0; count];
        parent.seek(SeekFrom::Start(absolute)).unwrap();
        parent.read_exact(&mut original).unwrap();
        assert_eq!(&original, &input[consumed..consumed + count]);
        consumed += count;
    }
}

#[test]
fn native_mapping_rejects_another_cow_even_with_the_same_parent_identity() {
    let fixture = fixture();
    let mapping = LvmCowMapping::new(&fixture.pool, fixture.index, Some(&fixture.disk)).unwrap();
    let other = cow(&fixture.path, &fixture.path.with_extension("other.cow"));
    assert!(mapping.translate_run(&other, 0, 1).is_err());
    assert!(!other.is_poisoned());
}

#[test]
fn native_read_only_mapping_cannot_authorize_overlay_writes() {
    let fixture = fixture();
    let mapping = LvmCowMapping::new(&fixture.pool, fixture.index, None).unwrap();
    assert!(mapping.translate_run(&fixture.disk, 0, 1).is_err());
}

#[test]
fn native_mapping_rechecks_current_cow_metadata_before_translation() {
    let fixture = fixture();
    let mapping = LvmCowMapping::new(&fixture.pool, fixture.index, Some(&fixture.disk)).unwrap();
    mapping.translate_run(&fixture.disk, 0, 1).unwrap();
    let metadata_start = fixture
        .pool
        .physical_volume_offsets()
        .iter()
        .find_map(|(_, start)| {
            let mut reader = CowDiskReader::new(fixture.disk.clone());
            let label = fs_lvm::label::parse_pv_label(&mut reader, *start).unwrap();
            label.metadata_areas.first().map(|area| start + area.offset)
        })
        .unwrap();
    let mut original = [0; 1];
    fixture
        .disk
        .read_exact_at(metadata_start, &mut original)
        .unwrap();
    fixture
        .disk
        .write_all_at(metadata_start, &[original[0] ^ 1])
        .unwrap();
    assert!(mapping.translate_run(&fixture.disk, 0, 1).is_err());
}

#[test]
fn native_mapping_uses_bounded_current_ranges_and_checks_eof_and_overflow() {
    let fixture = fixture();
    let mapping = LvmCowMapping::new(&fixture.pool, fixture.index, Some(&fixture.disk)).unwrap();
    let (_, length) = mapping
        .translate_run(&fixture.disk, 1, 8 * 1024 * 1024)
        .unwrap();
    assert_eq!(length, 1024 * 1024 - 1);
    assert!(mapping
        .translate_run(&fixture.disk, 80 * 1024 * 1024, 1)
        .is_err());
    assert!(mapping.translate_run(&fixture.disk, u64::MAX, 2).is_err());
    assert!(mapping.translate_run(&fixture.disk, 0, 0).is_err());
}

#[test]
fn native_mapping_rejects_invalidated_cow_and_accepts_current_data_only_edits() {
    let fixture = fixture();
    let mapping = LvmCowMapping::new(&fixture.pool, fixture.index, Some(&fixture.disk)).unwrap();
    let (physical, _) = mapping.translate_run(&fixture.disk, 0, 16).unwrap();
    fixture.disk.write_all_at(physical, &[0x38; 16]).unwrap();
    assert_eq!(
        mapping.translate_run(&fixture.disk, 0, 16).unwrap(),
        (physical, 16)
    );
    fixture.disk.invalidate();
    assert!(mapping.translate_run(&fixture.disk, 0, 16).is_err());
}

fn fixture() -> Fixture {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/cow-lvm-range");
    std::fs::create_dir_all(&base).unwrap();
    let root = tempfile::tempdir_in(base).unwrap();
    let path = root.path().join("native-pvs.raw");
    let mut output = File::create(&path).unwrap();
    let input_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    for (index, start) in [(0, 1024 * 1024), (1, 67 * 1024 * 1024)] {
        output.seek(SeekFrom::Start(start)).unwrap();
        let input = File::open(input_root.join(format!("pv-{index}.raw.gz"))).unwrap();
        std::io::copy(&mut flate2::read::GzDecoder::new(input), &mut output).unwrap();
    }
    drop(output);
    let disk = cow(&path, &root.path().join("overlay.cow"));
    let readers = (0..2)
        .map(|_| Box::new(CowDiskReader::new(disk.clone())) as Box<dyn EvidenceReader>)
        .collect();
    let pool = LvmPool::discover(readers, vec![1024 * 1024, 67 * 1024 * 1024]).unwrap();
    let index = pool
        .list_volumes()
        .iter()
        .position(|lv| lv.name == "logical")
        .unwrap();
    Fixture {
        _root: root,
        path,
        disk,
        pool,
        index,
    }
}

fn cow(path: &Path, overlay: &Path) -> Arc<CowDisk> {
    let parent =
        evidence_block::open_block_provider(path, evidence_block::EvidenceImageKind::Raw).unwrap();
    let mut file = File::open(path).unwrap();
    let mut buffer = vec![0; 64 * 1024];
    let mut digest = Sha256::new();
    loop {
        let count = file.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let identity = ParentIdentity::new(parent.len(), digest.finalize().into()).unwrap();
    Arc::new(CowDisk::create(overlay, parent, identity, CowDiskConfig::default()).unwrap())
}
