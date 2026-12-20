use super::super::*;
use crate::parallel_enum::ntfs::{
    arena::Scanned, mft_scan::prepare_mft_scan_from_reader, projection::Projection,
};
pub(super) use crate::parallel_enum::tests::ntfs_fixture as fixture;
use sha2::{Digest, Sha256};

fn run(bytes: &[u8], workers: usize, window: u64, batch: usize) -> (String, u64, u128, u64, u64) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("source.raw");
    std::fs::write(&path, bytes).unwrap();
    let factory =
        evidence_access::source_runtime::open_factory(&path, &domain::DataSourceKind::Raw).unwrap();
    let profiler = crate::import_pipeline::ImportProfiler::default();
    let mut profile = PhaseRecorder::new(Some(profiler.clone()), Some(1));
    let mut scan =
        prepare_mft_scan_from_reader(factory.open_reader().unwrap(), 0, &mut profile).unwrap();
    let cancel = AtomicBool::new(false);
    let mut catalog = Scanned::default();
    let mut next = 0;
    let start = std::time::Instant::now();
    collect_batches_with_budget(
        &mut scan,
        Some(factory.as_ref()),
        workers,
        &cancel,
        None,
        &mut profile,
        window,
        |chunk, _| {
            next += chunk.scanned_records;
            catalog.accept(chunk)
        },
    )
    .unwrap();
    let mut projection = Projection::prepare(
        catalog.complete(scan.total_records()).unwrap(),
        &cancel,
        None,
    )
    .unwrap();
    projection.validate(&cancel, None).unwrap();
    let mut hash = Sha256::new();
    let mut rows = 0;
    while let Some((records, _hold)) = projection
        .next_batch("source", 1, "root", &cancel, None, batch)
        .unwrap()
    {
        assert!(records.len() <= batch);
        rows += records.len();
        for file in records {
            hash.update(format!("{file:?}\n"));
        }
    }
    assert_eq!(rows, next as usize - 15);
    drop(profile);
    let report = profiler.report();
    let observed = report
        .samples
        .iter()
        .find(|s| s.phase == Phase::MftReadParseWall)
        .unwrap();
    (
        hex::encode(hash.finalize()),
        next,
        start.elapsed().as_nanos(),
        observed.mft_readers_actual.unwrap(),
        observed.max_reserved_mft_bytes.unwrap(),
    )
}

#[test]
fn workers_bytes_and_writer_batches_preserve_every_catalog_value_and_tail_record() {
    let bytes = fixture::image(20_003);
    let mut expected = None;
    for workers in [1, 2, 4] {
        for window in [64, 128, 256] {
            for batch in [1024, 10_000] {
                let (digest, scanned, _, actual, reserved) = run(
                    &bytes,
                    workers,
                    window * source_kernel::resources::MIB,
                    batch,
                );
                assert_eq!(scanned, 20_003);
                assert!(actual <= workers as u64);
                assert!(reserved <= window * source_kernel::resources::MIB);
                if let Some(expected) = &expected {
                    assert_eq!(&digest, expected)
                } else {
                    expected = Some(digest)
                }
            }
        }
    }
}
#[test]
#[ignore = "explicit native S3 grid; set FORENSICS_MFT_GRID_RECORDS"]
fn native_resource_grid() {
    let records = std::env::var("FORENSICS_MFT_GRID_RECORDS")
        .unwrap()
        .parse()
        .unwrap();
    let bytes = fixture::image(records);
    let mut expected = None;
    let mut conditions = Vec::new();
    for workers in [1, 2, 4] {
        for window in [64, 128, 256] {
            for batch in [1024, 10_000] {
                conditions.push((workers, window, batch));
            }
        }
    }
    for round in 0..5 {
        if round % 2 == 1 {
            conditions.reverse()
        }
        for &(workers, window, batch) in &conditions {
            let (digest, scanned, nanos, actual, reserved) = run(
                &bytes,
                workers,
                window * source_kernel::resources::MIB,
                batch,
            );
            assert_eq!(scanned, records as u64);
            if let Some(expected) = &expected {
                assert_eq!(&digest, expected)
            } else {
                expected = Some(digest.clone())
            }
            eprintln!(
                "[s3-native-grid] {}",
                serde_json::json!({"round":round,"workers":workers,"windowMiB":window,"writerBatch":batch,"actualReaders":actual,"reservedBytes":reserved,"elapsedNs":nanos,"catalogSha256":digest,"scanned":scanned})
            );
        }
    }
}
