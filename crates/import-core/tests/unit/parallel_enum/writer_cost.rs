use super::*;
use crate::parallel_enum::ntfs::writer::stage_batches;
use persistence_source::staging::{
    NtfsStagingRepo as Repo, StagingReadAccess, StagingSession, StagingWriteAccess,
};

fn records(count: usize) -> Vec<MftRecord> {
    std::iter::once(fake_mft_record(5, 5, ".", true))
        .chain(
            (16..count).map(|id| fake_mft_record(id as u64, 5, &format!("file-{id}.txt"), false)),
        )
        .collect()
}
#[test]
fn writer_batch_tail_empty_invalid_and_cancel_keep_counts_and_transaction_ownership() {
    let input = records(10_021);
    let mut reference = None;
    for batch in [1024, 2048, 4096, 10000] {
        let mut stage = fixtures::in_memory().unwrap();
        Repo::begin(&stage, "source", 1).unwrap();
        let rolled_back = stage.with_deferred_tx(|transaction| -> Result<(), ParallelEnumError> {
            let mut writer = transaction.mft_writer()?;
            let mut catalog = MftCatalog::default();
            let written = stage_batches(
                &mut catalog,
                &mut writer,
                &input,
                batch,
                &AtomicBool::new(false),
                None,
            )?;
            assert_eq!(written.rows, input.len() as u64);
            assert_eq!(written.batches, input.len().div_ceil(batch) as u64);
            assert!(written.maximum_records <= batch as u64);
            assert!(!transaction.is_autocommit());
            let empty = stage_batches(
                &mut catalog,
                &mut writer,
                &[],
                batch,
                &AtomicBool::new(false),
                None,
            )?;
            assert_eq!(
                (empty.rows, empty.batches, empty.maximum_records),
                (0, 0, 0)
            );
            assert!(stage_batches(
                &mut catalog,
                &mut writer,
                &input,
                0,
                &AtomicBool::new(false),
                None,
            )
            .is_err());
            assert!(matches!(
                stage_batches(
                    &mut catalog,
                    &mut writer,
                    &input,
                    batch,
                    &AtomicBool::new(true),
                    None,
                ),
                Err(ParallelEnumError::Cancelled)
            ));
            let stats = catalog.stats();
            if let Some(old) = reference {
                assert_eq!((stats.file_count, stats.dir_count, stats.total_size), old);
            } else {
                reference = Some((stats.file_count, stats.dir_count, stats.total_size));
            }
            Err(ParallelEnumError::Cancelled)
        });
        assert!(matches!(rolled_back, Err(ParallelEnumError::Cancelled)));
        assert_eq!(fixtures::ntfs_count(&stage).unwrap(), 0);
    }
}

#[test]
#[ignore = "explicit Release writer experiment; set FORENSICS_MFT_WRITER_RECORDS"]
fn native_writer_batch_cost() {
    let count: usize = std::env::var("FORENSICS_MFT_WRITER_RECORDS")
        .expect("set records")
        .parse()
        .unwrap();
    assert!((32..=1_000_000).contains(&count));
    let input = records(count);
    let mut result = Vec::new();
    for round in 0..5 {
        let sizes = if round % 2 == 0 {
            [1024, 2048, 4096, 10000]
        } else {
            [10000, 4096, 2048, 1024]
        };
        for batch in sizes {
            let temp = tempfile::tempdir().unwrap();
            let mut stage = StagingSession::open_partition(temp.path(), "writer", 1).unwrap();
            let mut stage_ns = 0;
            let mut commit_ns = 0;
            let stats = stage
                .with_deferred_tx_observed(
                    |transaction| -> Result<_, ParallelEnumError> {
                        Repo::begin(transaction, "writer", 1)?;
                        let mut writer = transaction.mft_writer()?;
                        let mut catalog = MftCatalog::default();
                        let start = Instant::now();
                        let stats = stage_batches(
                            &mut catalog,
                            &mut writer,
                            &input,
                            batch,
                            &AtomicBool::new(false),
                            None,
                        )?;
                        stage_ns = start.elapsed().as_nanos();
                        assert_eq!(stats.rows, input.len() as u64);
                        Ok(stats)
                    },
                    |elapsed, _| commit_ns = elapsed.as_nanos(),
                )
                .unwrap();
            let actual = fixtures::ntfs_count(&stage).unwrap();
            assert_eq!(actual, input.len() as u64);
            result.push(serde_json::json!({"round":round,"batchRecords":batch,"rows":actual,"stageNs":stage_ns,"commitNs":commit_ns,"writerBatches":stats.batches,"maximumBatchRecords":stats.maximum_records}));
        }
    }
    eprintln!(
        "[native-writer-cost] {}",
        serde_json::json!({"version":1,"records":count,"scope":"5 alternating rounds; native MftCatalog bookkeeping and 17-column cached writer; same partition transaction; not full workflow","results":result})
    );
}
