use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use evidence_core::{EvidenceReader, RawImageReader};
use fs_lvm::{
    read_plan::{NativeLvRange, NativeLvReadPlanLimits, NativeLvReadTarget},
    LvReader, LvmError, LvmPool,
};
use sha2::{Digest, Sha256};

#[test]
fn native_reader_streams_the_complete_kernel_oracle_in_bounded_windows() {
    let root = workspace();
    let (pool, _) = shared_pool(root.path());
    let index = volume_index(&pool, "logical");
    let mut reader = pool.open_volume(index).unwrap();
    assert!(reader.planned_window().is_none());
    let mut buffer = vec![0; 64 * 1024];
    let mut digest = Sha256::new();
    let mut count = 0;
    let mut windows = std::collections::BTreeSet::new();
    loop {
        let read = reader.read(&mut buffer).unwrap();
        if read == 0 {
            break;
        }
        count += read as u64;
        digest.update(&buffer[..read]);
        let plan = reader.planned_window().unwrap();
        assert!(plan.requested.length <= LvReader::MAX_WINDOW_BYTES);
        assert!(plan.spans.len() <= LvReader::READ_PLAN_LIMITS.max_spans);
        assert_eq!(plan.lv_uuid, pool.list_volumes()[index].uuid);
        windows.insert(plan.requested.start);
    }
    assert_eq!(count, 80 * 1024 * 1024);
    assert_eq!(windows.len(), 80);
    assert_eq!(
        hex::encode(digest.finalize()),
        "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586"
    );
}

#[test]
fn native_one_span_windows_fill_a_single_read_across_real_pvs() {
    let root = workspace();
    let (pool, files) = shared_pool(root.path());
    let index = volume_index(&pool, "logical");
    let range = NativeLvRange::new(63 * 1024 * 1024 - 73, 257).unwrap();
    let expected = source_bytes(&pool, index, range, &files);
    let mut reader = pool
        .open_volume_with_limits(index, one_span_limits())
        .unwrap();
    let selected = NativeLvRange::new(range.start, 73).unwrap();
    assert_eq!(
        reader.plan_read_range(selected).unwrap(),
        pool.plan_volume_read(index, selected).unwrap()
    );
    assert!(reader.planned_window().is_none());
    reader.seek(SeekFrom::Start(range.start)).unwrap();
    let mut actual = vec![0; range.length as usize];
    assert_eq!(reader.read(&mut actual).unwrap(), actual.len());
    assert_eq!(actual, expected);
    assert_eq!(reader.stream_position().unwrap(), range.end().unwrap());
    let plan = reader.planned_window().unwrap();
    assert_eq!(plan.spans.len(), 1);
    assert_eq!(plan.requested.start, 63 * 1024 * 1024);
    assert_eq!(plan.requested.length, 512);
}

#[test]
fn native_cross_pv_member_reads_match_independent_kernel_boundary_files() {
    let root = workspace();
    let files = (0..2)
        .map(|index| fixture("mdraid-cross-pv-ext4", &format!("pv-{index}"), root.path()))
        .collect::<Vec<_>>();
    let pool = open_pool(&files);
    for member in 0..2 {
        let index = volume_index(&pool, &format!("member{member}"));
        let expected = std::fs::read(
            fixture_root().join(format!("mdraid-cross-pv-ext4/member-{member}.boundary.bin")),
        )
        .unwrap();
        let mut reader = pool
            .open_volume_with_limits(index, one_span_limits())
            .unwrap();
        reader
            .seek(SeekFrom::Start(8 * 1024 * 1024 - 8193))
            .unwrap();
        let mut actual = vec![0; expected.len()];
        assert_eq!(reader.read(&mut actual).unwrap(), expected.len());
        assert_eq!(actual, expected);
        assert_eq!(reader.planned_window().unwrap().spans.len(), 1);
    }
}

#[test]
fn native_readers_keep_independent_positions_and_outlive_the_pool() {
    let root = workspace();
    let (pool, files) = shared_pool(root.path());
    let index = volume_index(&pool, "logical");
    let first_range = NativeLvRange::new(1025, 257).unwrap();
    let second_range = NativeLvRange::new(63 * 1024 * 1024 - 7, 33).unwrap();
    let first_expected = source_bytes(&pool, index, first_range, &files);
    let second_expected = source_bytes(&pool, index, second_range, &files);
    let mut first = pool.open_volume(index).unwrap();
    let mut second = pool.open_volume(index).unwrap();
    drop(pool);
    first.seek(SeekFrom::Start(first_range.start)).unwrap();
    second.seek(SeekFrom::Start(second_range.start)).unwrap();
    let mut first_bytes = vec![0; first_range.length as usize];
    let mut second_bytes = vec![0; second_range.length as usize];
    first.read_exact(&mut first_bytes[..17]).unwrap();
    second.read_exact(&mut second_bytes).unwrap();
    first.read_exact(&mut first_bytes[17..]).unwrap();
    assert_eq!(first_bytes, first_expected);
    assert_eq!(second_bytes, second_expected);
    assert_eq!(first.stream_position().unwrap(), first_range.end().unwrap());
    assert_eq!(
        second.stream_position().unwrap(),
        second_range.end().unwrap()
    );
}

#[test]
fn native_eof_empty_reads_and_checked_seeks_preserve_logical_positions() {
    let root = workspace();
    let (pool, files) = shared_pool(root.path());
    let index = volume_index(&pool, "logical");
    let size = pool.list_volumes()[index].size_bytes;
    let expected = source_bytes(
        &pool,
        index,
        NativeLvRange::new(size - 3, 3).unwrap(),
        &files,
    );
    let mut reader = pool.open_volume(index).unwrap();
    assert_eq!(reader.read(&mut []).unwrap(), 0);
    assert!(reader.planned_window().is_none());
    assert_eq!(reader.seek(SeekFrom::End(-3)).unwrap(), size - 3);
    let mut output = [0x91; 7];
    assert_eq!(reader.read(&mut output).unwrap(), 3);
    assert_eq!(&output[..3], expected.as_slice());
    assert_eq!(&output[3..], &[0x91; 4]);
    assert_eq!(reader.read(&mut output).unwrap(), 0);
    assert_eq!(reader.stream_position().unwrap(), size);
    assert!(reader.seek(SeekFrom::End(-(size as i64) - 1)).is_err());
    assert_eq!(reader.stream_position().unwrap(), size);
    assert_eq!(reader.seek(SeekFrom::Start(u64::MAX)).unwrap(), u64::MAX);
    assert!(reader.seek(SeekFrom::Current(1)).is_err());
    assert_eq!(reader.stream_position().unwrap(), u64::MAX);
    assert_eq!(reader.read(&mut output).unwrap(), 0);
}

#[test]
fn native_physical_truncation_propagates_the_actual_read_failure() {
    let root = workspace();
    let (pool, files) = shared_pool(root.path());
    let index = volume_index(&pool, "logical");
    let plan = pool
        .plan_volume_read(index, NativeLvRange::new(0, 32).unwrap())
        .unwrap();
    let NativeLvReadTarget::PhysicalVolume {
        pv_index,
        source_range,
        ..
    } = &plan.spans[0].target
    else {
        panic!("native linear volume must use actual PV bytes");
    };
    let ordered = ordered_files(&pool, &files);
    let mut reader = pool.open_volume(index).unwrap();
    File::options()
        .write(true)
        .open(&ordered[*pv_index])
        .unwrap()
        .set_len(source_range.start + 16)
        .unwrap();
    let mut output = [0; 32];
    let error = reader.read(&mut output).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(reader.stream_position().unwrap(), 0);
}

#[test]
fn native_reader_admission_keeps_typed_mapping_budget_errors() {
    let root = workspace();
    let (pool, _) = shared_pool(root.path());
    let index = volume_index(&pool, "logical");
    assert!(matches!(
        pool.open_volume_with_limits(
            index,
            NativeLvReadPlanLimits {
                max_visits: 1,
                max_spans: 1,
            }
        ),
        Err(LvmError::MappingTraversalLimit)
    ));
    assert!(matches!(
        pool.open_volume(usize::MAX),
        Err(LvmError::LvIndexOutOfRange {
            index: usize::MAX,
            ..
        })
    ));
}

#[test]
fn native_reader_inherits_actual_pv_read_granularity_and_scope_validation() {
    let root = workspace();
    let (pool, files) = shared_pool(root.path());
    let expected = files
        .iter()
        .map(|path| {
            RawImageReader::open(path)
                .unwrap()
                .preferred_read_granularity()
        })
        .max()
        .unwrap();
    let reader = pool.open_volume(volume_index(&pool, "logical")).unwrap();
    assert_eq!(reader.preferred_read_granularity(), expected);
    reader.validate_read_scope().unwrap();
}

fn one_span_limits() -> NativeLvReadPlanLimits {
    NativeLvReadPlanLimits {
        max_visits: 256,
        max_spans: 1,
    }
}

fn shared_pool(root: &Path) -> (LvmPool, Vec<PathBuf>) {
    let paths = (0..2)
        .map(|index| fixture("shared-ext4", &format!("pv-{index}"), root))
        .collect::<Vec<_>>();
    (open_pool(&paths), paths)
}

fn open_pool(paths: &[PathBuf]) -> LvmPool {
    LvmPool::discover(
        paths
            .iter()
            .map(|path| Box::new(RawImageReader::open(path).unwrap()) as Box<dyn EvidenceReader>)
            .collect(),
        vec![0; paths.len()],
    )
    .unwrap()
}

fn volume_index(pool: &LvmPool, name: &str) -> usize {
    pool.list_volumes()
        .iter()
        .position(|volume| volume.name == name)
        .unwrap()
}

fn ordered_files(pool: &LvmPool, paths: &[PathBuf]) -> Vec<PathBuf> {
    let labels = paths
        .iter()
        .map(|path| {
            let mut reader = RawImageReader::open(path).unwrap();
            (
                fs_lvm::label::parse_pv_label(&mut reader, 0)
                    .unwrap()
                    .pv_uuid,
                path,
            )
        })
        .collect::<Vec<_>>();
    pool.volume_group()
        .physical_volumes
        .iter()
        .map(|pv| {
            labels
                .iter()
                .find(|(uuid, _)| uuid.replace('-', "") == pv.uuid.replace('-', ""))
                .unwrap()
                .1
                .clone()
        })
        .collect()
}

fn source_bytes(pool: &LvmPool, index: usize, range: NativeLvRange, paths: &[PathBuf]) -> Vec<u8> {
    let plan = pool.plan_volume_read(index, range).unwrap();
    let paths = ordered_files(pool, paths);
    let mut output = Vec::new();
    for span in plan.spans {
        let NativeLvReadTarget::PhysicalVolume {
            pv_index,
            source_range,
            ..
        } = span.target
        else {
            panic!("expected native physical bytes");
        };
        let mut file = File::open(&paths[pv_index]).unwrap();
        file.seek(SeekFrom::Start(source_range.start)).unwrap();
        let mut bytes = vec![0; source_range.length as usize];
        file.read_exact(&mut bytes).unwrap();
        output.extend(bytes);
    }
    output
}

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native")
}

fn fixture(family: &str, name: &str, root: &Path) -> PathBuf {
    let path = root.join(format!("{family}-{name}.raw"));
    std::io::copy(
        &mut flate2::read::GzDecoder::new(
            File::open(fixture_root().join(family).join(format!("{name}.raw.gz"))).unwrap(),
        ),
        &mut File::create(&path).unwrap(),
    )
    .unwrap();
    path
}

fn workspace() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/lv-reader-native");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}
