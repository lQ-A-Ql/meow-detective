use std::{
    collections::BTreeSet,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

use domain::structure::{
    ByteRange, NativeReadPlanRef, NativeReadServiceKind, NativeReadTraceKind, ReadDemand,
    ReadIntent, ReadOperationPlan, ReadPriority, ReadVerification, SourceRevisionRef,
    StructureAttemptRef, StructureResourcePolicy, VerificationReceipt,
};
use persistence_sqlite::repositories::DataSourceRepo;
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::VerificationBatch;
use structure_runtime::structure_runtime::NativeTraceFactory;
use structure_runtime::structure_runtime::NativeTraceOutcome;
use structure_runtime::structure_runtime::NativeTraceReader;

pub fn policy() -> StructureResourcePolicy {
    StructureResourcePolicy {
        bytes: source_kernel::resources::GLOBAL_BYTES,
        readers: 2,
        handles: 64,
        cpu: 2,
        io_domains: 2,
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 64,
        page_rows: 8,
        page_bytes: 1024 * 1024,
    }
}

pub fn batch(root: &Path, attempt: &StructureAttemptRef) -> VerificationBatch {
    VerificationBatch::new(Some(attempt.clone()))
        .unwrap()
        .with_native_trace(Arc::new(NativeTraceFactory::new(root, &policy()).unwrap()))
        .unwrap()
}

pub fn demand(source: &SourceRevisionRef, size: u64, attempt: &StructureAttemptRef) -> ReadDemand {
    ReadDemand::new(
        source.clone(),
        format!("source-revision:{}:{}", source.source_id, source.revision),
        ReadIntent::ContentRead,
        domain::structure::ByteRangeSet::full(size).unwrap(),
        ReadPriority::Normal,
        None,
        true,
        vec!["sealed-native-range".into()],
        ReadVerification::ContentDigest,
    )
    .unwrap()
    .with_attempt(attempt.clone())
    .unwrap()
}

#[derive(Default)]
pub struct TraceCounts {
    pub events: u64,
    pub pages: u64,
    pub roots: u64,
    pub leaves: u64,
    pub logical_leaf_bytes: u64,
    pub decoded_bytes: u64,
    pub stored_bytes: u64,
    pub cached_units: u64,
    pub selections: u64,
    pub expanded_plans: BTreeSet<String>,
}

pub fn assert_sealed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    receipt: &VerificationReceipt,
    selected: &ReadOperationPlan,
) -> TraceCounts {
    receipt.validate().unwrap();
    let reference = receipt.native_trace.as_ref().unwrap();
    assert_eq!(
        reference.selected_plan,
        NativeReadPlanRef::from_plan(selected).unwrap()
    );
    assert!(reference.manifest_bytes > 0);
    let mut reader = NativeTraceReader::open(root, receipt).unwrap().unwrap();
    let manifest = reader.manifest().clone();
    assert_eq!(manifest.binding.source_revision, receipt.source_revision);
    assert_eq!(
        manifest.binding.dependency_revisions,
        receipt.dependency_revisions
    );
    assert_eq!(manifest.binding.attempt, receipt.attempt);
    assert_eq!(manifest.output_sha256, receipt.output_sha256);
    assert_eq!(manifest.page_count, reference.page_count);
    assert_eq!(manifest.event_count, reference.event_count);
    let stored_selected = reader.plan(&reference.selected_plan.sha256).unwrap();
    assert_eq!(*stored_selected, *selected);
    assert!(stored_selected.expansion.is_none());
    drop(stored_selected);
    let mut counts = TraceCounts::default();
    let mut readers = std::collections::BTreeMap::new();
    let mut verified_plans = BTreeSet::new();
    let measurement = persistence_source::instrumentation::ProcessMeasurement::start().unwrap();
    let started = std::time::Instant::now();
    let mut next_index = manifest.page_count;
    while let Some(page) = reader.next_page().unwrap() {
        next_index -= 1;
        assert_eq!(page.index, next_index);
        assert!(page.records.len() <= manifest.page_rows as usize);
        assert!(serde_json::to_vec(&*page).unwrap().len() as u64 <= manifest.page_bytes);
        counts.pages += 1;
        for record in &page.records {
            counts.events += 1;
            let actual = reader.plan_for(record).unwrap();
            if verified_plans.insert(record.plan_record_sha256.clone()) {
                assert_eq!(
                    NativeReadPlanRef::from_plan(&actual).unwrap().sha256,
                    record.attempt.plan_sha256
                );
                if let Some(expansion) = &actual.expansion {
                    expansion.validate(selected, &actual).unwrap();
                    assert_eq!(expansion.selected, reference.selected_plan);
                    assert!(
                        expansion.output_range.length()
                            <= domain::structure::NATIVE_READ_PAGE_BYTES
                    );
                    counts
                        .expanded_plans
                        .insert(record.attempt.plan_sha256.clone());
                } else {
                    assert_eq!(*actual, *selected);
                }
            }
            let NativeTraceOutcome::Succeeded { result } = &record.outcome else {
                panic!("successful immutable trace contains a failed native read")
            };
            result.validate(&record.attempt).unwrap();
            if let Some(selection) = &result.selection {
                selection.validate(&record.attempt).unwrap();
                counts.selections += 1;
            }
            if record.attempt.parent_sequence.is_none() {
                assert_eq!(record.attempt.operation_id, selected.root_operation_id);
                assert_eq!(record.attempt.plan_sha256, reference.selected_plan.sha256);
                counts.roots += 1;
            }
            if record.attempt.kind == NativeReadTraceKind::Leaf {
                counts.leaves += 1;
                counts.logical_leaf_bytes += result.bytes_read;
                assert_backing_bytes(
                    connection,
                    &mut readers,
                    &record.attempt,
                    &result.output_sha256,
                );
            }
            if let Some(service) = &result.service {
                counts.decoded_bytes += service.decoded_bytes;
                counts.stored_bytes += service.stored_bytes;
                counts.cached_units +=
                    u64::from(service.kind == NativeReadServiceKind::VerifiedCache);
            }
        }
    }
    assert_eq!(next_index, 0);
    assert_eq!(counts.events, reference.event_count);
    assert_eq!(counts.pages, reference.page_count);
    assert_eq!(reader.manifest().plan_count, reference.plan_count);
    assert!(reader.next_page().unwrap().is_none());
    let counters = measurement.snapshot();
    println!(
        "trace verification events={} pages={} elapsed_ms={} point_reads={} bytes_read={} write_batches={} database_opens={}",
        counts.events,
        counts.pages,
        started.elapsed().as_millis(),
        counters.point_reads,
        counters.bytes_read,
        counters.write_batches,
        counters.database_opens
    );
    counts
}

fn assert_backing_bytes(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    readers: &mut std::collections::BTreeMap<String, Box<dyn evidence_core::EvidenceReader>>,
    attempt: &domain::structure::NativeReadTraceAttempt,
    expected: &str,
) {
    let backing = attempt.backing.as_ref().unwrap();
    let id = domain::DataSourceId(backing.capture.source.source_id.clone());
    if !readers.contains_key(&id.0) {
        let repo = DataSourceRepo::new(connection);
        let kind = repo.source_kind(&id).unwrap();
        let path = std::path::PathBuf::from(repo.source_path(&id).unwrap());
        let reader = evidence_access::source_runtime::open_factory_with_cancel(
            &path,
            &kind,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
        .open_reader()
        .unwrap();
        readers.insert(id.0.clone(), reader);
    }
    let reader = readers.get_mut(&id.0).unwrap();
    let mut bytes = vec![0; attempt.range.length() as usize];
    reader.seek(SeekFrom::Start(attempt.range.start())).unwrap();
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(hex::encode(Sha256::digest(&bytes)), expected);
}

pub fn whole_range(size: u64) -> ByteRange {
    ByteRange::new(0, size).unwrap()
}
