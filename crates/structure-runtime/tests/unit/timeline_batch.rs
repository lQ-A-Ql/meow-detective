use std::{collections::BTreeMap, sync::atomic::AtomicBool};

use chrono::{TimeZone, Utc};
use domain::{
    evidence_lineage::{GenerationRef, ReceiptRef},
    structure::{
        RunKey, RunOwner, SnapshotAnalysisReceipt, SourceRevisionRef, StructureAttemptRef,
    },
};
use persistence_source::store::TimelineRecord;
use source_kernel::resource_budget::{ResourcePool, Resources};

use super::*;

fn binding() -> LineageBinding {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    let receipt = SnapshotAnalysisReceipt::new(
        source.clone(),
        vec![source],
        "target".into(),
        std::collections::BTreeSet::from(["input".into()]),
        "generation".into(),
        "a".repeat(64),
        "b".repeat(64),
        StructureAttemptRef {
            attempt_id: "attempt".into(),
            owner: "owner".into(),
        },
        "native-processing".into(),
        "analysis-v1".into(),
    )
    .unwrap();
    LineageBinding {
        owner: RunOwner {
            key: RunKey {
                case_id: "case".into(),
                run_id: "run".into(),
            },
            attempt_id: "attempt".into(),
            owner_id: "owner".into(),
        },
        work_key: "work".into(),
        definition_sha256: "c".repeat(64),
        receipt: ReceiptRef::from_snapshot(&receipt).unwrap(),
        parser_id: "native-processing".into(),
        parser_version: "1".into(),
        policy_version: "analysis-v1".into(),
    }
}

fn records(generation: &GenerationRef) -> Vec<(TimelineRecord, EvidenceRef)> {
    (0..128)
        .map(|index| {
            let parent = format!("file-{}", index % 3);
            (
                TimelineRecord {
                    id: format!("event-{index:03}"),
                    data_source_id: "source".into(),
                    source_object_id: parent.clone(),
                    event_type: "activity".into(),
                    timestamp: Utc.timestamp_opt(1_700_000_000 + index, 0).unwrap(),
                    title: format!("event {index}"),
                    description: "native evidence activity".into(),
                    parser_id: Some("native-parser".into()),
                    parser_version: Some("1".into()),
                    confidence: None,
                    source_attribution: None,
                    attrs: BTreeMap::new(),
                },
                EvidenceRef::file(generation.clone(), domain::FileEntryId(parent)).unwrap(),
            )
        })
        .collect()
}

fn pool(cpu: u64) -> ResourcePool {
    ResourcePool::new(Resources {
        cpu,
        workers: cpu,
        ..Default::default()
    })
}

#[test]
fn parallel_timeline_facts_preserve_exact_serial_bytes_order_and_release_cpu_permits() {
    let binding = binding();
    let generation = binding.receipt.generation().clone();
    let cancel = AtomicBool::new(false);
    let batch = TimelineBatch {
        binding: &binding,
        generation: &generation,
        processing_kind: &serde_json::json!("timeline"),
        cancel: &cancel,
        deadline_unix_ms: None,
    };
    let mut expected = None;
    for cpu in [1, 2, 8] {
        let pool = pool(cpu);
        let _scope = pool.enter();
        let prepared = batch.prepare(records(&generation)).unwrap();
        let mut fact_bytes = Vec::with_capacity(prepared.len());
        let mut decoded_facts = Vec::with_capacity(prepared.len());
        let mut raw_facts = Vec::with_capacity(prepared.len());
        for (index, encoded) in prepared.into_iter().enumerate() {
            let fact = encoded.fact();
            assert_eq!(
                fact.version.definition().subject.local_id(),
                Some(format!("event-{index:03}").as_str())
            );
            assert_eq!(fact.version.definition().fixed_inputs.len(), 1);
            let record = fact.record.as_ref().unwrap();
            assert_eq!(
                fact.version.definition().payload["recordSha256"],
                infrastructure::hashing::sha256_bytes(&serde_json::to_vec(record).unwrap())
            );
            let direct = serde_json::to_vec(fact).unwrap();
            let raw = encoded.into_raw();
            assert_eq!(raw.get().as_bytes(), direct.as_slice());
            decoded_facts.push(
                serde_json::from_slice::<super::super::pages::PreparedFact>(&direct).unwrap(),
            );
            fact_bytes.push(direct);
            raw_facts.push(raw);
        }
        let binding_sha256 = super::super::page_storage::binding_digest(&binding).unwrap();
        let mut previous = None;
        let mut pages = Vec::new();
        for (index, (raw_chunk, fact_chunk)) in raw_facts
            .chunks(16)
            .zip(decoded_facts.chunks(16))
            .enumerate()
        {
            let encoded_page = super::super::page_storage::EncodedStoredPage {
                binding_sha256: &binding_sha256,
                index: index as u64,
                previous: previous.as_ref(),
                facts: raw_chunk,
            };
            let bytes = serde_json::to_vec(&encoded_page).unwrap();
            let reference =
                persistence_sqlite::repositories::evidence_lineage_repo::SealedLineagePage {
                    binding_sha256: binding_sha256.clone(),
                    index: index as u64,
                    previous: previous.clone(),
                    facts: fact_chunk
                        .iter()
                        .map(|fact| {
                            serde_json::from_value(serde_json::to_value(fact).unwrap()).unwrap()
                        })
                        .collect(),
                };
            assert_eq!(bytes, serde_json::to_vec(&reference).unwrap());
            let cursor =
                persistence_sqlite::repositories::evidence_lineage_repo::SealedLineageCursor {
                    index: index as u64,
                    page_sha256: infrastructure::hashing::sha256_bytes(&bytes),
                };
            let verified =
                persistence_sqlite::repositories::evidence_lineage_repo::VerifiedLineagePage::decode(
                    &bytes,
                    &cursor,
                    &binding_sha256,
                    8,
                    16,
                    bytes.len() as u64,
                    std::num::NonZeroUsize::MIN,
                )
                .unwrap();
            assert_eq!(verified.cursor(), &cursor);
            previous = Some(cursor);
            pages.push(bytes);
        }
        let bytes = (fact_bytes, pages);
        if let Some(expected) = &expected {
            assert_eq!(&bytes, expected);
        } else {
            expected = Some(bytes);
        }
        assert_eq!(pool.snapshot().0, Resources::default());
        assert_eq!(pool.snapshot().1.cpu, cpu);
        assert_eq!(pool.snapshot().1.workers, cpu - 1);
    }
}

#[test]
fn encoded_page_matches_serde_bytes_for_quotes_escapes_control_chars_and_non_ascii() {
    let binding = binding();
    let generation = binding.receipt.generation().clone();
    let cancel = AtomicBool::new(false);
    let batch = TimelineBatch {
        binding: &binding,
        generation: &generation,
        processing_kind: &serde_json::json!("timeline"),
        cancel: &cancel,
        deadline_unix_ms: None,
    };
    let tricky_titles = [
        "quote \"escaped\" and slash \\ path C:\\Windows\\System32\\cmd.exe",
        "controls \u{0000}\u{0008}\u{000c}\n\r\t\u{001f} end",
        "中文证据路径 /var/log/审计记录_🔍_e\u{0301}.log",
        "json-like {\"nested\":[1,2,\"\\u003cscript\\u003e\"]}",
    ];
    let inputs = tricky_titles
        .iter()
        .enumerate()
        .map(|(index, title)| {
            let mut attrs = BTreeMap::new();
            attrs.insert("raw".into(), serde_json::json!(title));
            attrs.insert(
                "escapedKey\"\\".into(),
                serde_json::json!({"text": title, "ctrl": "\u{0001}\u{001b}"}),
            );
            let parent = format!("file-{index}");
            (
                TimelineRecord {
                    id: format!("special-{index}"),
                    data_source_id: "source".into(),
                    source_object_id: parent.clone(),
                    event_type: "activity".into(),
                    timestamp: Utc.timestamp_opt(1_700_000_000 + index as i64, 0).unwrap(),
                    title: (*title).to_owned(),
                    description: format!("desc: {title}"),
                    parser_id: Some("native-parser".into()),
                    parser_version: Some("1".into()),
                    confidence: None,
                    source_attribution: None,
                    attrs,
                },
                EvidenceRef::file(generation.clone(), domain::FileEntryId(parent)).unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let pool = pool(4);
    let _scope = pool.enter();
    let encoded_facts = batch.prepare(inputs).unwrap();
    let binding_sha256 = super::super::page_storage::binding_digest(&binding).unwrap();
    let mut previous = None;
    let mut encoded_iter = encoded_facts.into_iter();
    for page_index in 0..2 {
        let mut reference_facts = Vec::new();
        let mut raw_facts = Vec::new();
        let mut fact_bytes_sum = 0u64;
        for _ in 0..2 {
            let item = encoded_iter.next().unwrap();
            reference_facts
                .push(serde_json::from_value(serde_json::to_value(item.fact()).unwrap()).unwrap());
            fact_bytes_sum += item.byte_len();
            raw_facts.push(item.into_raw());
        }
        let header_len = super::super::page_storage::header_byte_len(
            &binding_sha256,
            page_index as u64,
            previous.as_ref(),
        )
        .unwrap();
        let predicted_len = header_len + fact_bytes_sum + (raw_facts.len() - 1) as u64;
        let encoded_bytes = serde_json::to_vec(&super::super::page_storage::EncodedStoredPage {
            binding_sha256: &binding_sha256,
            index: page_index as u64,
            previous: previous.as_ref(),
            facts: &raw_facts,
        })
        .unwrap();
        let reference_bytes = serde_json::to_vec(
            &persistence_sqlite::repositories::evidence_lineage_repo::SealedLineagePage {
                binding_sha256: binding_sha256.clone(),
                index: page_index as u64,
                previous: previous.clone(),
                facts: reference_facts,
            },
        )
        .unwrap();
        assert_eq!(encoded_bytes, reference_bytes);
        assert_eq!(predicted_len, encoded_bytes.len() as u64);
        let cursor = persistence_sqlite::repositories::evidence_lineage_repo::SealedLineageCursor {
            index: page_index as u64,
            page_sha256: infrastructure::hashing::sha256_bytes(&encoded_bytes),
        };
        let verified =
            persistence_sqlite::repositories::evidence_lineage_repo::VerifiedLineagePage::decode(
                &encoded_bytes,
                &cursor,
                &binding_sha256,
                2,
                2,
                encoded_bytes.len() as u64,
                std::num::NonZeroUsize::new(2).unwrap(),
            )
            .unwrap();
        assert_eq!(verified.page().facts.len(), 2);
        previous = Some(cursor);
    }
}

#[test]
fn timeline_batch_cancellation_and_deadline_release_all_reserved_resources() {
    let binding = binding();
    let generation = binding.receipt.generation().clone();
    for cancelled in [false, true] {
        let pool = pool(4);
        let _scope = pool.enter();
        let cancel = AtomicBool::new(cancelled);
        let batch = TimelineBatch {
            binding: &binding,
            generation: &generation,
            processing_kind: &serde_json::json!("timeline"),
            cancel: &cancel,
            deadline_unix_ms: (!cancelled).then_some(1),
        };
        assert!(batch.prepare(records(&generation)).is_err());
        assert_eq!(pool.snapshot().0, Resources::default());
    }
}

#[test]
fn timeline_batch_uses_only_available_cpu_and_worker_capacity() {
    let binding = binding();
    let generation = binding.receipt.generation().clone();
    let pool = pool(4);
    let _scope = pool.enter();
    let retained = pool
        .acquire(
            Resources {
                cpu: 3,
                workers: 3,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let batch = TimelineBatch {
        binding: &binding,
        generation: &generation,
        processing_kind: &serde_json::json!("timeline"),
        cancel: &AtomicBool::new(false),
        deadline_unix_ms: None,
    };
    assert_eq!(batch.prepare(records(&generation)).unwrap().len(), 128);
    assert_eq!(pool.snapshot().0.cpu, 3);
    assert_eq!(pool.snapshot().1.cpu, 4);
    drop(retained);
    assert_eq!(pool.snapshot().0, Resources::default());
}
