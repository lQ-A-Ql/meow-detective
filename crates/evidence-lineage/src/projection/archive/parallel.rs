use std::{sync::atomic::AtomicBool, sync::OnceLock, time::Instant};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::{
    ArchiveWorkRunner, EvidenceLineageRepo, LineageArchiveRecord as NativeRecord,
    SealedLineagePage, SerialArchiveWorkRunner, SnapshotProjectionEvidence,
};
use persistence_sqlite::CaseWriteSession;

use super::super::super::{
    record_batch::{ComputeLanes, ComputeLanesRunner, YieldThrottle},
    LineageManifest, LineagePublicationError as Error, LineagePublicationResult as Result,
};
use super::history::HistoryBatch;
use super::{measure_wall, ArchiveBuild, ArchivePage};

const MICRO_BATCH_ROWS: usize = 256;
const MICRO_BATCH_BYTES: usize = 1024 * 1024;

#[allow(clippy::too_many_arguments)]
pub(super) fn append_archive_chunk(
    build: &mut ArchiveBuild,
    connection: &CaseWriteSession,
    manifest: &LineageManifest,
    current: &mut ArchivePage,
    snapshot: &mut SnapshotProjectionEvidence,
    cancel: &AtomicBool,
    policy: &StructureResourcePolicy,
    until: Option<Instant>,
) -> Result<()> {
    let verified = &current.verified;
    let remaining = &mut current.remaining;
    let membership = snapshot.resume_page(&mut current.membership)?;
    let evidence = membership.evidence();
    let repo = EvidenceLineageRepo::new(connection);
    let page = verified.page();
    if current.history.is_none() {
        current.history = Some(measure_wall("lineageArchiveHistoryBatch", || {
            HistoryBatch::prepare(verified, *remaining, build.previous.as_deref())
        })?);
    }
    let history = current.history.as_ref().ok_or(Error::Binding)?;
    let lanes = ComputeLanes::try_acquire_worker(MICRO_BATCH_ROWS, 0)?;
    let runner_owned = lanes.as_ref().map(ComputeLanesRunner);
    let runner: &dyn ArchiveWorkRunner = match &runner_owned {
        Some(r) => r,
        None => &SerialArchiveWorkRunner,
    };
    let mut throttle = YieldThrottle::new();
    while *remaining > history.start {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let pos = *remaining - 1;
        // The single summary fact is the target/analysis receipt used by ordinary reports.
        if page.index == 0 && pos == 0 {
            *remaining = 0;
            break;
        }
        let positions = collect_micro_batch(verified, *remaining, history.start);
        let links = build_execution_links(page, manifest, &positions, cancel, runner)?;
        let mut batch = Vec::with_capacity(positions.len());
        let mut next_remaining = *remaining;
        for (pos, link) in positions.into_iter().zip(links) {
            let fact = &page.facts[pos];
            repo.validate_archive_record(fact, &link, evidence, build.object_version.as_ref())?;
            batch.push(NativeRecord {
                version: fact.version.clone(),
                relation: fact.relation,
                execution: link,
                page: verified.cursor().page_blake3.clone(),
                position: pos.try_into().map_err(|_| Error::Binding)?,
                previous: None,
                first_publication: false,
            });
            next_remaining = pos;
            let row_bytes = verified.fact_byte_len(pos).unwrap_or(0);
            throttle.check(row_bytes, cancel, policy.deadline_unix_ms)?;
        }
        build.writer.append_batch_with_runner(
            batch,
            |index, key| history.get(index, key),
            cancel,
            runner,
        )?;
        *remaining = next_remaining;
        if until.is_some_and(|end| Instant::now() >= end) {
            break;
        }
    }
    if *remaining == history.start {
        current.history = None;
    }
    if *remaining == 0 {
        build.writer.complete_page()?;
    }
    Ok(())
}

fn collect_micro_batch(
    verified: &persistence_sqlite::repositories::VerifiedLineagePage,
    remaining: usize,
    start: usize,
) -> Vec<usize> {
    let page = verified.page();
    let mut positions = Vec::with_capacity(remaining.saturating_sub(start).min(MICRO_BATCH_ROWS));
    let mut bytes = 0usize;
    let mut cursor = remaining;
    while cursor > start && positions.len() < MICRO_BATCH_ROWS {
        let pos = cursor - 1;
        if page.index == 0 && pos == 0 {
            break;
        }
        let len = verified.fact_byte_len(pos).unwrap_or(512);
        if !positions.is_empty() && bytes.saturating_add(len) > MICRO_BATCH_BYTES {
            break;
        }
        bytes = bytes.saturating_add(len);
        positions.push(pos);
        cursor = pos;
    }
    positions
}

fn build_execution_links(
    page: &SealedLineagePage,
    manifest: &LineageManifest,
    positions: &[usize],
    cancel: &AtomicBool,
    runner: &dyn ArchiveWorkRunner,
) -> Result<Vec<domain::evidence_lineage::ExecutionEvidenceLink>> {
    if !runner.is_parallel() {
        let mut links = Vec::with_capacity(positions.len());
        for &pos in positions {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(Error::Io(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "evidence read cancelled",
                )));
            }
            links.push(crate::publication::execution_link(
                &manifest.binding,
                &page.facts[pos],
            )?);
        }
        return Ok(links);
    }
    let slots: Vec<OnceLock<Result<domain::evidence_lineage::ExecutionEvidenceLink>>> =
        (0..positions.len()).map(|_| OnceLock::new()).collect();
    runner.run_indexed(positions.len(), cancel, &|idx| {
        let fact = &page.facts[positions[idx]];
        let _ = slots[idx].set(crate::publication::execution_link(&manifest.binding, fact));
    });
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "evidence read cancelled",
        )));
    }
    let mut links = Vec::with_capacity(slots.len());
    for slot in slots {
        links.push(slot.into_inner().ok_or_else(|| {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "evidence read cancelled",
            ))
        })??);
    }
    Ok(links)
}
