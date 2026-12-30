use crate as source_kernel;
use domain::{
    structure::{
        AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, ReadPriority, SourceCaptureRef,
        SourceRevisionRef,
    },
    CaseId,
};
use source_kernel::resources::Resources;

use crate::source_runtime::leaf_schedule::LeafScheduler;
use source_kernel::source_runtime::sweep_leaf_ranges;
use source_kernel::source_runtime::ClassSnapshot;
use source_kernel::source_runtime::ConsumerTarget;
use source_kernel::source_runtime::GoalId;
use source_kernel::source_runtime::HostIoDomainId;
use source_kernel::source_runtime::LeafConsumer;
use source_kernel::source_runtime::LeafInterval;
use source_kernel::source_runtime::LeafRangeDemand;
use source_kernel::source_runtime::LeafReadIdentity;
use source_kernel::source_runtime::LeafReadKey;
use source_kernel::source_runtime::LeafScheduleError;
use source_kernel::source_runtime::LeafWorkRequest;
use source_kernel::source_runtime::ReadyTicket;
use source_kernel::source_runtime::SchedulerLimits;
use source_kernel::source_runtime::SweepBudget;
use source_kernel::source_runtime::SweepResult;
use source_kernel::source_runtime::TicketId;
use source_kernel::source_runtime::LEAF_QUANTUM_BYTES;

const Q: u64 = LEAF_QUANTUM_BYTES;
const I: ReadPriority = ReadPriority::Interactive;
const N: ReadPriority = ReadPriority::Normal;
const D: ReadPriority = ReadPriority::Deferred;

fn key() -> LeafReadKey {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    LeafReadKey::new(LeafReadIdentity {
        case_id: CaseId("case".into()),
        backing: BackingVersionRef::new(
            SourceCaptureRef::new(source.clone(), AcquisitionId("capture".into())).unwrap(),
            "backing".into(),
            Some("a".repeat(64)),
            "file-version".into(),
        )
        .unwrap(),
        source_revision: source,
        file_version: Some("file-v1".into()),
        space: AddressSpace::PhysicalByte,
        transform_identity: "identity".into(),
        verification_unit: "unit-v1".into(),
        version_witness_sha256: "b".repeat(64),
        policy_version: "policy-v1".into(),
    })
    .unwrap()
}

fn consumer(goal: &str, name: &str, priority: ReadPriority) -> LeafConsumer {
    LeafConsumer {
        target: ConsumerTarget::new(GoalId::new(goal).unwrap(), name, format!("output-{name}"))
            .unwrap(),
        priority,
        deadline_unix_ms: None,
    }
}

fn scheduler() -> LeafScheduler {
    LeafScheduler::new(SchedulerLimits {
        max_domains: 4,
        max_work_items: 256,
        max_consumers: 512,
        max_poll_steps: 128,
    })
    .unwrap()
}

fn request(index: u64, consumer: LeafConsumer, bytes: u64) -> LeafWorkRequest {
    LeafWorkRequest {
        domain: HostIoDomainId::unknown(),
        key: key(),
        range: ByteRange::new(index * Q, bytes).unwrap(),
        consumer,
        estimated_service_bytes: bytes,
        resources: Resources {
            bytes,
            readers: 1,
            handles: 1,
            ..Default::default()
        },
    }
}

fn enqueue(queue: &mut LeafScheduler, id: u64, goal: &str, priority: ReadPriority) -> TicketId {
    let work = request(id, consumer(goal, &id.to_string(), priority), Q);
    queue.submit(work).unwrap()
}

fn ready(schedule: &mut LeafScheduler) -> ReadyTicket {
    schedule
        .poll_ready(&HostIoDomainId::unknown(), 0)
        .ticket
        .unwrap()
}

fn snapshot(schedule: &LeafScheduler) -> [ClassSnapshot; 3] {
    schedule
        .domain_snapshot(&HostIoDomainId::unknown())
        .unwrap()
}

fn sweep_budget() -> SweepBudget {
    SweepBudget {
        max_inputs: 8,
        max_fragments: 16,
        max_output_links: 32,
    }
}

fn demand(start: u64, length: u64, name: &str) -> LeafRangeDemand {
    LeafRangeDemand {
        key: key(),
        range: ByteRange::new(start, length).unwrap(),
        consumer: consumer("goal", name, N),
    }
}

#[test]
fn leaf_identity_separates_every_immutable_dimension() {
    let original = key();
    assert_eq!(original.identity().source_revision.revision, u64::MAX);
    for dimension in 0..10 {
        let mut changed = original.identity().clone();
        match dimension {
            0 => {
                changed.case_id.0 = "case-2".into();
                changed.source_revision.case_id = "case-2".into();
                changed.backing.capture.source.case_id = "case-2".into();
            }
            1 => changed.backing.instance_id = "backing-2".into(),
            2 => {
                changed.source_revision.revision -= 1;
                changed.backing.capture.source.revision -= 1;
            }
            3 => changed.file_version = Some("file-v2".into()),
            4 => changed.space = AddressSpace::File,
            5 => changed.transform_identity = "decompress-v1".into(),
            6 => changed.verification_unit = "unit-v2".into(),
            7 => changed.version_witness_sha256 = "c".repeat(64),
            8 => changed.policy_version = "policy-v2".into(),
            _ => changed.backing.change_token = "changed-file".into(),
        }
        assert_ne!(LeafReadKey::new(changed).unwrap().id(), original.id());
    }
    let mut invalid = original.identity().clone();
    invalid.source_revision.case_id = "foreign".into();
    assert!(LeafReadKey::new(invalid).is_err());
    for dimension in 0..2 {
        let mut invalid = original.identity().clone();
        if dimension == 0 {
            invalid.source_revision.source_id = "different-source".into();
        } else {
            invalid.source_revision.revision -= 1;
        }
        assert!(LeafReadKey::new(invalid).is_err());
    }
}

#[test]
fn unknown_host_domain_is_shared_and_consumer_outputs_remain_distinct() {
    assert_eq!(HostIoDomainId::unknown(), HostIoDomainId::default());
    assert_eq!(HostIoDomainId::unknown().as_known(), None);
    let known = HostIoDomainId::known("device-1").unwrap();
    assert_eq!(known.as_known(), Some("device-1"));
    assert_ne!(known, HostIoDomainId::unknown());
    assert!(HostIoDomainId::known(" ").is_err());
    let first = consumer("goal", "same", I).target;
    let other =
        ConsumerTarget::new(first.goal().clone(), first.consumer_id(), "other-output").unwrap();
    assert_ne!(first, other);
    assert_eq!(first.target_id(), "output-same");
    assert_eq!(first.goal().as_str(), "goal");
}

#[test]
fn sweep_emits_a_a_plus_b_b_with_half_open_boundaries() {
    let inputs = [demand(0, 8, "A"), demand(4, 8, "B")];
    let result: SweepResult = sweep_leaf_ranges(&inputs, sweep_budget()).unwrap();
    let ranges = result
        .intervals
        .iter()
        .map(|part: &LeafInterval| part.range)
        .collect::<Vec<_>>();
    assert_eq!(
        ranges,
        vec![
            ByteRange::new(0, 4).unwrap(),
            ByteRange::new(4, 4).unwrap(),
            ByteRange::new(8, 4).unwrap()
        ]
    );
    assert_eq!(
        result
            .intervals
            .iter()
            .map(|part| part.consumers.len())
            .collect::<Vec<_>>(),
        [1, 2, 1]
    );
    assert_eq!(result.output_links, 4);
    let reverse = [inputs[1].clone(), inputs[0].clone()];
    assert_eq!(sweep_leaf_ranges(&reverse, sweep_budget()).unwrap(), result);
    let touching =
        sweep_leaf_ranges(&[demand(0, 4, "A"), demand(4, 4, "B")], sweep_budget()).unwrap();
    assert!(touching
        .intervals
        .iter()
        .all(|part| part.consumers.len() == 1));
}

#[test]
fn sweep_preserves_u64_precision_and_counts_duplicate_subscriptions_once() {
    let start = u64::MAX - 8;
    let result = sweep_leaf_ranges(
        &[demand(start, 8, "A"), demand(start + 2, 4, "A")],
        sweep_budget(),
    )
    .unwrap();
    assert_eq!(result.intervals.len(), 3);
    assert_eq!(result.intervals[0].range.start(), start);
    assert_eq!(result.intervals[2].range.end(), u64::MAX);
    assert!(result
        .intervals
        .iter()
        .all(|part| part.consumers.len() == 1));
    let mut distinct = demand(start, 8, "B");
    let mut identity = distinct.key.identity().clone();
    identity.policy_version = "different-policy".into();
    distinct.key = LeafReadKey::new(identity).unwrap();
    let separated = sweep_leaf_ranges(&[demand(start, 8, "A"), distinct], sweep_budget()).unwrap();
    assert_eq!(separated.intervals.len(), 2);
    assert!(separated
        .intervals
        .iter()
        .all(|part| part.consumers.len() == 1));
}

#[test]
fn sweep_enforces_input_fragment_and_output_budgets() {
    let inputs = [demand(0, 8, "A"), demand(4, 8, "B")];
    for (field, expected) in [
        (0, "sweep_inputs"),
        (1, "sweep_fragments"),
        (2, "sweep_output_links"),
    ] {
        let mut budget = sweep_budget();
        match field {
            0 => budget.max_inputs = 1,
            1 => budget.max_fragments = 2,
            _ => budget.max_output_links = 3,
        }
        assert!(matches!(
            sweep_leaf_ranges(&inputs, budget),
            Err(LeafScheduleError::BudgetExceeded(label)) if label == expected
        ));
    }
    assert!(matches!(
        sweep_leaf_ranges(&[demand(0, 0, "A")], sweep_budget()),
        Err(LeafScheduleError::EmptyRange)
    ));
    let mut conflict = inputs[0].clone();
    conflict.consumer.priority = I;
    assert!(matches!(
        sweep_leaf_ranges(&[inputs[0].clone(), conflict], sweep_budget()),
        Err(LeafScheduleError::ConsumerConflict)
    ));
}

#[test]
fn drr_serves_priority_classes_in_eight_four_one_byte_ratio() {
    let mut schedule = scheduler();
    for (class, priority) in [I, N, D].into_iter().enumerate() {
        for index in 0..40 {
            enqueue(
                &mut schedule,
                class as u64 * 40 + index,
                &format!("goal-{class}"),
                priority,
            );
        }
    }
    let mut served = [0; 3];
    for _ in 0..26 {
        let selected = ready(&mut schedule);
        assert_eq!(selected.resources.readers, 1);
        assert_eq!(selected.estimated_service_bytes, Q);
        let class = match selected.priority {
            I => 0,
            N => 1,
            D => 2,
        };
        served[class] += 1;
        schedule.complete(selected.id, Q).unwrap();
    }
    assert_eq!(served, [16, 8, 2]);
}

#[test]
fn drr_priority_and_actual_service_settlement_follow_real_raw_reads() {
    use std::io::{Read, Seek, SeekFrom};
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/leaf-drr-native");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("source.raw");
    let bytes = (0..2 * Q)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(&path, &bytes).unwrap();
    let mut reader = evidence_core::RawImageReader::open(&path).unwrap();
    let mut schedule = scheduler();
    for (class, priority) in [I, N, D].into_iter().enumerate() {
        for index in 0..40 {
            let id = class as u64 * 40 + index;
            let mut work = request(
                id,
                consumer(&format!("goal-{class}"), &id.to_string(), priority),
                Q,
            );
            work.range = ByteRange::new(id * 512, Q).unwrap();
            schedule.submit(work).unwrap();
        }
    }
    let mut served = [0u64; 3];
    let mut output = vec![0; Q as usize];
    for _ in 0..26 {
        let selected = ready(&mut schedule);
        reader
            .seek(SeekFrom::Start(selected.range.start()))
            .unwrap();
        let before = evidence_core::EvidenceReader::read_metrics(&reader).stored_bytes;
        reader.read_exact(&mut output).unwrap();
        assert_eq!(
            output,
            bytes[selected.range.start() as usize..selected.range.end() as usize]
        );
        let actual = evidence_core::EvidenceReader::read_metrics(&reader).stored_bytes - before;
        served[selected.priority as usize] += actual;
        schedule.complete(selected.id, actual).unwrap();
    }
    assert_eq!(served, [16 * Q, 8 * Q, 2 * Q]);
    let selected = ready(&mut schedule);
    reader
        .seek(SeekFrom::Start(selected.range.start()))
        .unwrap();
    let before = evidence_core::EvidenceReader::read_metrics(&reader).stored_bytes;
    reader.read_exact(&mut output[..137]).unwrap();
    let actual = evidence_core::EvidenceReader::read_metrics(&reader).stored_bytes - before;
    let target = selected.consumers[0].target.clone();
    schedule.cancel_consumer(&target);
    schedule.complete(selected.id, actual).unwrap();
    assert_eq!(actual, 137);
    assert_eq!(schedule.consumer_count(), 93);
}

#[test]
fn goals_receive_equal_bytes_with_different_work_sizes() {
    let mut schedule = scheduler();
    for index in 0..16 {
        schedule
            .submit(request(index, consumer("A", &format!("{index}"), I), Q / 2))
            .unwrap();
        schedule
            .submit(request(
                index + 32,
                consumer("B", &format!("{index}"), I),
                Q,
            ))
            .unwrap();
    }
    let mut bytes = [0; 2];
    for _ in 0..12 {
        let selected = ready(&mut schedule);
        let index = usize::from(selected.charged_goal.as_str() == "B");
        bytes[index] += selected.estimated_service_bytes;
        schedule
            .complete(selected.id, selected.estimated_service_bytes)
            .unwrap();
    }
    assert_eq!(bytes, [4 * Q, 4 * Q]);
}

#[test]
fn actual_service_corrects_both_deficits_and_keeps_negative_debt() {
    let mut schedule = scheduler();
    for index in 0..3 {
        enqueue(&mut schedule, index, "goal", N);
    }
    let selected = ready(&mut schedule);
    schedule.complete(selected.id, 3 * Q).unwrap();
    let observed = snapshot(&schedule);
    assert_eq!(observed[1].deficit_bytes, i128::from(Q));
    assert_eq!(observed[1].goals[0].deficit_bytes, -i128::from(2 * Q));
    let next = ready(&mut schedule);
    schedule.complete(next.id, Q / 2).unwrap();
    assert_eq!(
        snapshot(&schedule)[1].goals[0].deficit_bytes,
        i128::from(Q / 2)
    );
}

#[test]
fn cancellation_changes_only_its_target_and_reclassifies_remaining_priority() {
    let mut schedule = scheduler();
    let first = request(0, consumer("interactive", "first", I), Q);
    let mut second = first.clone();
    second.consumer = consumer("deferred", "second", D);
    let id = schedule.submit(first.clone()).unwrap();
    assert_eq!(schedule.submit(second.clone()).unwrap(), id);
    let changes = schedule.cancel_consumer(&first.consumer.target);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].remaining_priority, Some(D));
    assert!(!changes[0].all_cancelled);
    let selected = ready(&mut schedule);
    assert_eq!(selected.priority, D);
    assert_eq!(selected.consumers, vec![second.consumer]);
    assert_eq!(selected.key, first.key);
    assert_eq!(selected.range, first.range);
}

#[test]
fn updating_a_live_consumer_moves_queued_work_to_its_new_class() {
    let mut schedule = scheduler();
    let work = request(0, consumer("goal", "consumer", D), Q);
    let id = schedule.submit(work.clone()).unwrap();
    let mut changed = work.consumer;
    changed.priority = I;
    schedule.update_consumer(id, changed).unwrap();
    let selected = ready(&mut schedule);
    assert_eq!(selected.priority, I);
    assert_eq!(selected.charged_goal.as_str(), "goal");
}

#[test]
fn deadline_equality_expires_only_the_corresponding_consumer() {
    let mut schedule = scheduler();
    let mut first = request(0, consumer("A", "first", I), Q);
    first.consumer.deadline_unix_ms = Some(100);
    let mut second = first.clone();
    second.consumer = consumer("B", "second", N);
    let id = schedule.submit(first.clone()).unwrap();
    schedule.submit(second.clone()).unwrap();
    assert!(schedule.expire(99).is_empty());
    let poll = schedule.poll_ready(&HostIoDomainId::unknown(), 100);
    assert_eq!(poll.expired.len(), 1);
    assert_eq!(poll.expired[0].ticket_id, id);
    let ready = poll.ticket.unwrap();
    assert_eq!(ready.priority, N);
    assert_eq!(ready.next_consumer_deadline_unix_ms, None);
    assert_eq!(ready.consumers, vec![second.consumer]);
}

#[test]
fn abandoned_issued_ticket_cannot_remove_new_shared_work_on_completion() {
    let mut schedule = scheduler();
    let original = request(0, consumer("goal", "consumer", I), Q);
    let old = schedule.submit(original.clone()).unwrap();
    ready(&mut schedule);
    let changes = schedule.cancel_consumer(&original.consumer.target);
    assert!(changes[0].issued && changes[0].all_cancelled);
    assert!(schedule.ticket_status(old).unwrap().consumers.is_empty());
    let replacement = schedule.submit(original.clone()).unwrap();
    assert_ne!(old.get(), replacement.get());
    schedule.complete(old, Q).unwrap();
    assert_eq!(schedule.submit(original).unwrap(), replacement);
    assert_eq!(schedule.work_count(), 1);
    assert_eq!(schedule.consumer_count(), 1);
}

#[test]
fn empty_queues_reset_and_late_corrections_cannot_credit_a_new_epoch() {
    let mut schedule = scheduler();
    let first = enqueue(&mut schedule, 0, "goal", I);
    let second = request(1, consumer("goal", "second", I), Q);
    schedule.submit(second.clone()).unwrap();
    assert_eq!(ready(&mut schedule).id, first);
    schedule.cancel_consumer(&second.consumer.target);
    let empty = snapshot(&schedule);
    assert_eq!(empty[0].deficit_bytes, 0);
    assert!(empty[0].goals.is_empty());
    enqueue(&mut schedule, 2, "goal", I);
    schedule.complete(first, 0).unwrap();
    let fresh = snapshot(&schedule);
    assert_eq!(fresh[0].deficit_bytes, 0);
    assert_eq!(fresh[0].goals[0].deficit_bytes, 0);
}

#[test]
fn host_domains_have_independent_queues_and_admission_retry_refunds_service() {
    let mut schedule = scheduler();
    let mut known = request(0, consumer("goal", "known", I), Q);
    known.domain = HostIoDomainId::known("host-device").unwrap();
    let id = schedule.submit(known.clone()).unwrap();
    let unknown = enqueue(&mut schedule, 1, "other", D);
    let selected = schedule.poll_ready(&known.domain, 0).ticket.unwrap();
    assert_eq!(selected.id, id);
    assert_eq!(selected.domain, known.domain);
    schedule.retry_admission(id).unwrap();
    assert!(!schedule.ticket_status(id).unwrap().issued);
    assert_eq!(schedule.poll_ready(&known.domain, 0).ticket.unwrap().id, id);
    assert_eq!(ready(&mut schedule).id, unknown);
    schedule.complete(id, Q).unwrap();
    assert!(schedule.domain_snapshot(&known.domain).is_none());
}

#[test]
fn bounded_poll_yields_while_large_work_accumulates_deficit() {
    let mut schedule = LeafScheduler::new(SchedulerLimits {
        max_domains: 1,
        max_work_items: 1,
        max_consumers: 1,
        max_poll_steps: 1,
    })
    .unwrap();
    let id = schedule
        .submit(request(0, consumer("goal", "large", I), 5 * Q))
        .unwrap();
    let first = schedule.poll_ready(&HostIoDomainId::unknown(), 0);
    assert!(first.ticket.is_none() && first.needs_poll);
    let mut issued = None;
    for _ in 0..16 {
        let poll = schedule.poll_ready(&HostIoDomainId::unknown(), 0);
        if let Some(ticket) = poll.ticket {
            issued = Some(ticket);
            break;
        }
        assert!(poll.needs_poll);
    }
    assert_eq!(issued.unwrap().id, id);
}

#[test]
fn scheduler_limits_and_conflicts_fail_without_partial_enqueues() {
    let mut schedule = LeafScheduler::new(SchedulerLimits {
        max_domains: 1,
        max_work_items: 1,
        max_consumers: 1,
        max_poll_steps: 8,
    })
    .unwrap();
    let original = request(0, consumer("goal", "one", I), Q);
    let id = schedule.submit(original.clone()).unwrap();
    assert_eq!(schedule.submit(original.clone()).unwrap(), id);
    let mut conflict = original.clone();
    conflict.estimated_service_bytes += 1;
    assert!(matches!(
        schedule.submit(conflict),
        Err(LeafScheduleError::WorkConflict)
    ));
    assert!(schedule
        .submit(request(1, consumer("goal", "two", I), Q))
        .is_err());
    let mut subscriber = original;
    subscriber.consumer = consumer("goal", "extra", N);
    assert!(schedule.submit(subscriber).is_err());
    assert_eq!(schedule.work_count(), 1);
    assert_eq!(schedule.consumer_count(), 1);
    assert!(matches!(
        schedule.complete(id, Q),
        Err(LeafScheduleError::NotIssued)
    ));
    assert!(matches!(
        schedule.retry_admission(id),
        Err(LeafScheduleError::NotIssued)
    ));
}

#[test]
fn submit_swept_merges_overlapping_demands_into_shared_elementary_tickets() {
    let mut schedule = scheduler();
    let domain = HostIoDomainId::known("nvme-0").unwrap();
    let unit_resources = Resources {
        bytes: 4,
        readers: 1,
        handles: 1,
        ..Default::default()
    };
    let mut interactive = demand(0, 8, "A");
    interactive.consumer.priority = I;
    let mut background = demand(4, 8, "B");
    background.consumer.priority = D;
    let scheduled = schedule
        .submit_swept(
            domain.clone(),
            &[interactive.clone(), background.clone()],
            sweep_budget(),
            unit_resources,
        )
        .unwrap();
    assert_eq!(scheduled.len(), 3);
    assert_eq!(scheduled[0].0.range, ByteRange::new(0, 4).unwrap());
    assert_eq!(scheduled[1].0.range, ByteRange::new(4, 4).unwrap());
    assert_eq!(scheduled[2].0.range, ByteRange::new(8, 4).unwrap());
    assert_eq!(schedule.work_count(), 3);
    assert_eq!(schedule.consumer_count(), 4);
    let shared_status = schedule.ticket_status(scheduled[1].1).unwrap();
    assert_eq!(shared_status.consumers.len(), 2);
    assert_eq!(shared_status.priority, Some(I));
    // Re-submitting an identical demand batch reuses existing tickets.
    let repeated = schedule
        .submit_swept(
            domain.clone(),
            &[interactive, background],
            sweep_budget(),
            unit_resources,
        )
        .unwrap();
    assert_eq!(
        repeated.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        scheduled.iter().map(|(_, id)| *id).collect::<Vec<_>>()
    );
    // Capacity overflow fails atomically without partial enqueues.
    let mut tight = LeafScheduler::new(SchedulerLimits {
        max_domains: 1,
        max_work_items: 2,
        max_consumers: 8,
        max_poll_steps: 8,
    })
    .unwrap();
    assert!(matches!(
        tight.submit_swept(
            domain,
            &[demand(0, 8, "A"), demand(4, 8, "B")],
            sweep_budget(),
            unit_resources,
        ),
        Err(LeafScheduleError::BudgetExceeded("scheduler_work_items"))
    ));
    assert_eq!(tight.work_count(), 0);
    assert_eq!(tight.consumer_count(), 0);
}
