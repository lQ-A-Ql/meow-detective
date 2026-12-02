#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_derived_fixture.rs"]
mod native;
#[path = "support/native_operation_trace.rs"]
mod trace;

use std::{
    collections::BTreeSet,
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{ByteRange, ByteRangeSet, NativeReadTraceKind};
use evidence_access::structure_access::open_verified_view;
use evidence_core::EvidenceReader;
use native::NativeDerived;
use sha2::{Digest, Sha256};
use trace::{access, TraceObserver};

fn assert_cross_member_trace(native: NativeDerived, range: ByteRange) {
    let cancel = AtomicBool::new(false);
    let expected = trace::native_bytes(&native, &[range]);
    let (access, binding) = access(&native, &[range], &cancel);
    assert_eq!(binding.dependency_revisions.len(), native.parents.len() + 1);
    let observer = Arc::new(TraceObserver::new(binding));
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut actual = vec![];
    view.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    trace::assert_successes(&native, &observer);
    assert_eq!(
        trace::observed_sources(&observer),
        native
            .parents
            .iter()
            .map(|parent| parent.source_id.clone())
            .collect()
    );
    let events = observer.events();
    assert!(events
        .windows(2)
        .any(|pair| pair[0].attempt.sequence > pair[1].attempt.sequence));
    let leaves = events
        .iter()
        .filter(|event| event.attempt.kind == NativeReadTraceKind::Leaf)
        .collect::<Vec<_>>();
    assert_eq!(
        leaves
            .iter()
            .map(|event| event.result.as_ref().unwrap().bytes_read)
            .sum::<u64>(),
        range.length()
    );
    if native.source.kind == domain::DataSourceKind::MdRaid {
        assert_eq!(
            leaves
                .iter()
                .map(|event| event.attempt.slot.unwrap())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([0, 1])
        );
        assert!(leaves.iter().all(|event| event.attempt.role == "direct"));
        assert!(leaves.iter().all(|event| event.attempt.algorithm.is_none()));
        let selections = events
            .iter()
            .filter_map(|event| event.result.as_ref().unwrap().selection.as_ref())
            .collect::<Vec<_>>();
        assert!(!selections.is_empty());
        assert!(selections.iter().all(|selection| {
            selection.branch == domain::structure::NativeReadSelectionBranch::Direct
                && selection.inputs.len() == 1
        }));
    }
}

#[test]
fn actual_md_over_cross_pv_lvm_records_only_executed_leaves_and_native_slots() {
    assert_cross_member_trace(
        NativeDerived::md(),
        ByteRange::new(14_671_871, 16_386).unwrap(),
    );
}

#[test]
fn actual_cross_pv_lv_records_original_ranges_revisions_and_output_digests() {
    assert_cross_member_trace(
        NativeDerived::lv(),
        ByteRange::new(63 * 1024 * 1024 - 4093, 8177).unwrap(),
    );
}

#[test]
fn a_cached_page_reuses_the_actual_successful_producer_without_new_leaf_reads() {
    let native = NativeDerived::md();
    let range = ByteRange::new(7331, 8177).unwrap();
    let cancel = AtomicBool::new(false);
    let expected = trace::native_bytes(&native, &[range]);
    let (access, binding) = access(&native, &[range], &cancel);
    let observer = Arc::new(TraceObserver::new(binding));
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut first = vec![0; range.length() as usize];
    view.read_exact(&mut first).unwrap();
    assert_eq!(first, expected);
    let before = observer.events();
    let producer = before
        .iter()
        .find(|event| {
            event.attempt.parent_sequence.is_none()
                && event.attempt.range == range
                && event.attempt.kind == NativeReadTraceKind::Operation
        })
        .unwrap();
    assert!(producer.result.is_ok());
    view.seek(SeekFrom::Start(17)).unwrap();
    let mut reused = [0; 257];
    view.read_exact(&mut reused).unwrap();
    assert_eq!(reused, expected[17..17 + 257]);
    let events = observer.events();
    assert_eq!(events.len(), before.len() + 1);
    let event = events.last().unwrap();
    assert_eq!(event.attempt.kind, NativeReadTraceKind::CacheReuse);
    assert_eq!(event.attempt.parent_sequence, None);
    assert_eq!(
        event.attempt.range,
        ByteRange::new(range.start() + 17, reused.len() as u64).unwrap()
    );
    let success = event.result.as_ref().unwrap();
    assert_eq!(success.cached_from, Some(producer.attempt.sequence));
    assert_eq!(success.bytes_read, 0);
    assert_eq!(success.output_sha256, hex::encode(Sha256::digest(reused)));
    trace::assert_successes(&native, &observer);
}

#[test]
fn trace_binding_rejects_source_revision_dependency_scope_and_generation_changes() {
    let native = NativeDerived::lv();
    let range = ByteRange::new(7331, 8177).unwrap();
    let cancel = AtomicBool::new(false);
    for field in ["source", "dependency", "scope", "generation"] {
        let (access, mut binding) = access(&native, &[range], &cancel);
        match field {
            "source" => {
                let previous = binding.source_revision.clone();
                binding.source_revision.revision += 1;
                *binding
                    .dependency_revisions
                    .iter_mut()
                    .find(|reference| **reference == previous)
                    .unwrap() = binding.source_revision.clone();
            }
            "dependency" => {
                binding
                    .dependency_revisions
                    .iter_mut()
                    .find(|reference| **reference != binding.source_revision)
                    .unwrap()
                    .revision += 1
            }
            "scope" => binding.scope_fingerprint = hex::encode(Sha256::digest(b"other scope")),
            "generation" => binding.generation_identity.push_str("-changed"),
            _ => unreachable!(),
        }
        binding.validate().unwrap();
        let observer = Arc::new(TraceObserver::new(binding));
        let mut view = open_verified_view(access, &cancel).unwrap();
        assert_eq!(
            view.bind_operation_trace(observer.clone())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData,
            "{field}"
        );
        assert!(observer.events().is_empty());
        assert!(observer.plans.lock().unwrap().is_empty());
    }
}

#[test]
fn an_existing_untraced_page_requires_a_fresh_read_before_binding() {
    let native = NativeDerived::md();
    let range = ByteRange::new(7331, 8177).unwrap();
    let cancel = AtomicBool::new(false);
    let (access, binding) = access(&native, &[range], &cancel);
    let observer = Arc::new(TraceObserver::new(binding));
    let mut view = open_verified_view(access, &cancel).unwrap();
    let mut before = vec![0; range.length() as usize];
    view.read_exact(&mut before).unwrap();
    assert_eq!(
        view.bind_operation_trace(observer.clone())
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert!(observer.events().is_empty());
    view.configure_fresh_read();
    view.seek(SeekFrom::Start(0)).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut after = vec![0; before.len()];
    view.read_exact(&mut after).unwrap();
    assert_eq!(after, before);
    trace::assert_successes(&native, &observer);
    assert!(observer
        .events()
        .iter()
        .any(|event| event.attempt.kind == NativeReadTraceKind::Leaf));
}

#[test]
fn a_page_outside_the_trace_range_is_rejected_before_any_leaf_is_attempted() {
    let native = NativeDerived::lv();
    let range = ByteRange::new(7331, 8177).unwrap();
    let cancel = AtomicBool::new(false);
    let (access, mut binding) = access(&native, &[range], &cancel);
    binding.ranges = ByteRangeSet::new(native.size, [ByteRange::new(7331, 17).unwrap()]).unwrap();
    let observer = Arc::new(TraceObserver::new(binding));
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    assert_eq!(
        view.read_exact(&mut [0; 18]).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert!(observer.events().is_empty());
    assert!(observer.plans.lock().unwrap().is_empty());
}

#[test]
fn a_real_member_removed_after_planning_records_the_failed_leaf_and_failed_output() {
    let native = NativeDerived::md();
    let range = ByteRange::new(7331, 8177).unwrap();
    let cancel = AtomicBool::new(false);
    let (access, binding) = access(&native, &[range], &cancel);
    let observer = Arc::new(TraceObserver::new(binding));
    let path = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
        &native.case.connection,
    )
    .source_path(&domain::DataSourceId(native.parents[0].source_id.clone()))
    .unwrap();
    *observer.remove_on_plan.lock().unwrap() = Some(path.into());
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut output = vec![0; range.length() as usize];
    assert!(view.read_exact(&mut output).is_err());
    assert!(output.iter().all(|byte| *byte == 0));
    let events = observer.events();
    let failed = events
        .iter()
        .filter(|event| event.attempt.kind == NativeReadTraceKind::Leaf && event.result.is_err())
        .collect::<Vec<_>>();
    assert!(!failed.is_empty());
    assert!(failed.iter().all(|event| {
        let failure = event.result.as_ref().unwrap_err();
        failure.bytes_read == 0
            && failure.kind == io::ErrorKind::Other
            && event.attempt.backing.as_ref().unwrap().capture.source == native.parents[0]
    }));
    assert!(events
        .iter()
        .any(|event| { event.attempt.parent_sequence.is_none() && event.result.is_err() }));
    assert!(!events
        .iter()
        .any(|event| { event.attempt.parent_sequence.is_none() && event.result.is_ok() }));
}

#[test]
fn actual_native_selection_rejects_duplicate_or_ancestor_inputs_and_keeps_cache_selection_indirect()
{
    let native = NativeDerived::md();
    let range = ByteRange::new(7331, 8177).unwrap();
    let cancel = AtomicBool::new(false);
    let (access, binding) = access(&native, &[range], &cancel);
    let observer = Arc::new(TraceObserver::new(binding));
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut bytes = vec![0; range.length() as usize];
    view.read_exact(&mut bytes).unwrap();
    let events = observer.events();
    let event = events
        .iter()
        .find(|event| {
            event
                .result
                .as_ref()
                .is_ok_and(|result| result.selection.is_some())
        })
        .unwrap();
    let selection = event.result.as_ref().unwrap().selection.as_ref().unwrap();
    let mut duplicate = selection.clone();
    duplicate.inputs.push(duplicate.inputs[0].clone());
    assert!(duplicate.validate(&event.attempt).is_err());
    let mut ancestor = selection.clone();
    ancestor.inputs[0].sequence = event.attempt.sequence;
    assert!(ancestor.validate(&event.attempt).is_err());
    let mut incorrect = selection.clone();
    incorrect.branch = domain::structure::NativeReadSelectionBranch::Raid6Q;
    assert!(incorrect.validate(&event.attempt).is_err());
    view.seek(SeekFrom::Start(0)).unwrap();
    view.read_exact(&mut bytes).unwrap();
    let events = observer.events();
    let reused = events.last().unwrap();
    assert_eq!(reused.attempt.kind, NativeReadTraceKind::CacheReuse);
    let success = reused.result.as_ref().unwrap();
    assert!(success.cached_from.is_some());
    assert!(success.selection.is_none());
    trace::assert_successes(&native, &observer);
}
