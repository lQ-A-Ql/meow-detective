use super::{
    arena::Scanned, enrichment::ReadPlan, mft_scan, parallel_scan, projection::Projection,
};
use crate::import_pipeline::profile::{Counters, PhaseRecorder};
use crate::parallel_enum::{
    batch_sink::EnumerationStats, ParallelEnumError as Error, PartitionWork,
};
use domain::import::benchmark::ImportBenchmarkPhase as Phase;
use evidence_core::EvidenceReader;
use persistence_source::staging::CatalogMerge;
use std::sync::atomic::AtomicBool;

pub(crate) struct PreparedPartition {
    projection: Projection,
    index: u32,
}

impl PreparedPartition {
    pub(crate) fn replace_placeholder(
        mut self,
        catalog: CatalogMerge,
        source: &str,
        name: &str,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> persistence_sqlite::DbResult<()> {
        catalog.replace_ntfs_placeholder(self.index, name, cancel, |root| {
            self.projection
                .next_batch(source, self.index, root, cancel, deadline, 4096)
        })
    }

    pub(crate) fn counts(&self) -> (u64, u64, u64, u64) {
        let stats = self.projection.arena.stats;
        (
            stats.file_count,
            stats.dir_count,
            stats.total_size,
            stats.directory_index_failures,
        )
    }

    pub(crate) fn append(
        mut self,
        catalog: &mut CatalogMerge,
        source: &str,
        name: &str,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> persistence_sqlite::DbResult<u64> {
        catalog.append_ntfs(self.index, name, cancel, |root| {
            self.projection
                .next_batch(source, self.index, root, cancel, deadline, 4096)
        })
    }
}

pub(crate) fn from_partition(
    partition: &PartitionWork,
    cancel: &AtomicBool,
    deadline: Option<u64>,
    progress: Option<&dyn Fn(u64, u64)>,
    profile: &mut PhaseRecorder,
) -> Result<PreparedPartition, Error> {
    let scan = mft_scan::prepare_mft_scan(partition, profile, cancel)?;
    let plan = ReadPlan {
        factory: partition.reader_factory.as_deref(),
        workers: partition.mft_workers,
        offset: partition.volume_offset,
        cancel,
        deadline,
    };
    prepare(scan, plan, partition.index, progress, profile)
}

pub(crate) fn from_reader(
    reader: Box<dyn EvidenceReader>,
    partition: u32,
    cancel: &AtomicBool,
    deadline: Option<u64>,
) -> Result<PreparedPartition, Error> {
    Error::check_active(cancel, deadline)?;
    let mut profile = PhaseRecorder::new(None, Some(partition as usize));
    let scan = mft_scan::prepare_mft_scan_from_reader(reader, 0, &mut profile)?;
    let plan = ReadPlan {
        factory: None,
        workers: 1,
        offset: 0,
        cancel,
        deadline,
    };
    prepare(scan, plan, partition as usize, None, &mut profile)
}

fn prepare(
    mut scan: mft_scan::MftScan,
    plan: ReadPlan<'_>,
    partition: usize,
    progress: Option<&dyn Fn(u64, u64)>,
    profile: &mut PhaseRecorder,
) -> Result<PreparedPartition, Error> {
    let index = u32::try_from(partition).map_err(|_| Error::InvalidPlan)?;
    let mut blocks = Scanned::default();
    let record_bytes = u64::from(scan.record_size());
    parallel_scan::collect_batches(
        &mut scan,
        plan.factory,
        plan.workers,
        plan.cancel,
        plan.deadline,
        profile,
        |batch, profile| {
            if batch.logical_bytes != batch.scanned_records * record_bytes {
                return Err(Error::MftParams("invalid MFT logical byte count".into()));
            }
            profile.measure(Phase::MftArenaIngest, || blocks.accept(batch))?;
            if let Some(progress) = progress {
                let EnumerationStats {
                    file_count,
                    dir_count,
                    total_size,
                    ..
                } = blocks.stats;
                progress(file_count + dir_count, total_size);
            }
            Ok(())
        },
    )?;
    scan.release_buffer();
    let mut arena = profile.measure(Phase::MftArenaIngest, || {
        blocks.complete(scan.total_records())
    })?;
    plan.complete(&mut arena, scan.take_reader()?, profile)?;
    let mut projection = profile.measure(Phase::MftPathResolve, || {
        Projection::prepare(arena, plan.cancel, plan.deadline)
    })?;
    profile.measure(Phase::MftValidate, || {
        projection.validate(plan.cancel, plan.deadline)
    })?;
    profile.count(
        Phase::MftValidate,
        Counters {
            materialized_path_rows: Some(projection.arena.facts.len() as u64),
            ..Default::default()
        },
    );
    Ok(PreparedPartition { projection, index })
}
