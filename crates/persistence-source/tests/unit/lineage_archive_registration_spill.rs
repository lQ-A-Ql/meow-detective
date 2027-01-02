use super::*;
use domain::{
    evidence_lineage::{
        AssertionIdentity, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
        VerificationClaim, VerificationKind,
    },
    structure::{ObjectVersionId, SourceRevisionRef, StructureAttemptRef},
    ArtifactId, FileEntryId,
};
use persistence_sqlite::repositories::VerifiedArchiveRecords;

struct TestInput {
    execution: ExecutionEvidenceLink,
    subject: EvidenceRef,
    fixed_inputs: Vec<EvidenceRef>,
}

impl RegistrationInput for TestInput {
    fn execution(&self) -> &ExecutionEvidenceLink {
        &self.execution
    }
    fn subject(&self) -> &EvidenceRef {
        &self.subject
    }
    fn fixed_inputs(&self) -> &[EvidenceRef] {
        &self.fixed_inputs
    }
}

fn test_gen(case_id: &str, source_id: &str, rev: u64, digest_byte: u8) -> GenerationRef {
    GenerationRef::new(
        SourceRevisionRef {
            case_id: case_id.into(),
            source_id: source_id.into(),
            revision: rev,
        },
        format!("{digest_byte:02x}").repeat(32),
    )
    .unwrap()
}

fn make_exec(generation: &GenerationRef, seq: usize) -> ExecutionEvidenceLink {
    ExecutionEvidenceLink::new(
        EvidenceRef::assertion(
            AssertionIdentity::new(
                generation.case_id(),
                format!("exec-k-{seq}"),
                format!("evidence-assertion-version-v1-{seq:064x}"),
            )
            .unwrap(),
        )
        .unwrap(),
        "run",
        "work",
        StructureAttemptRef {
            attempt_id: "attempt".into(),
            owner: "owner".into(),
        },
        VerificationClaim::new(
            ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), "rcpt").unwrap(),
            VerificationKind::MetadataAnalysis,
            domain::evidence_lineage::EvidenceScope::subject(),
            None,
        )
        .unwrap(),
    )
    .unwrap()
}

fn count_tmp_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp"))
        .count()
}

fn write_sample_records(
    root: &Path,
    budget: usize,
) -> (
    GenerationRef,
    VerifiedRegistration,
    Vec<(EvidenceRef, Vec<EvidenceRef>)>,
) {
    let gen = test_gen("case", "source", 1, 0xaa);
    let other_gen = test_gen("case", "other-src", 2, 0xbb);
    let file_shared = EvidenceRef::file(gen.clone(), FileEntryId("shared-file".into())).unwrap();
    let cross_file = EvidenceRef::file(other_gen, FileEntryId("cross-file".into())).unwrap();
    let obj_ver = EvidenceRef::object_version("case", ObjectVersionId("obj-v1".into())).unwrap();
    let src_ref = EvidenceRef::source_revision(gen.source_revision().clone()).unwrap();
    let mut writer = RegistrationWriter::with_budget(root, budget).unwrap();
    let mut expected = Vec::new();
    for i in 0..8usize {
        let exec = make_exec(&gen, 0);
        let subj = EvidenceRef::artifact(gen.clone(), ArtifactId(format!("art-{i}"))).unwrap();
        let fixed_inputs = vec![
            file_shared.clone(),
            cross_file.clone(),
            obj_ver.clone(),
            src_ref.clone(),
        ];
        let rec = TestInput {
            execution: exec,
            subject: subj.clone(),
            fixed_inputs: fixed_inputs.clone(),
        };
        let prior_assertion = EvidenceRef::assertion(
            AssertionIdentity::new(
                "case",
                "prior-k",
                format!("evidence-assertion-version-v1-{:064x}", 100 + i),
            )
            .unwrap(),
        )
        .unwrap();
        let outputs = vec![ArchivedOutputAssertion {
            assertion: prior_assertion,
            subject: subj.clone(),
            fixed_inputs: if i % 2 == 0 {
                fixed_inputs.clone()
            } else {
                vec![file_shared.clone()]
            },
            relation: LineageRelationKind::ContentDependency,
            ledger_sequence: (i + 1) as u64,
        }];
        let inspected = ArchivedSubjectInspect {
            matched_reference: Some(subj.clone()),
            outputs,
        };
        writer
            .push(&rec, Some(&inspected), &mut |_| Ok(true))
            .unwrap();
        expected.push((subj, fixed_inputs));
    }
    let finished = writer.finish(expected.len() as u64).unwrap();
    (gen, finished, expected)
}

#[test]
fn expanded_history_is_charged_for_every_restored_reference() {
    let generation = test_gen("case", "source", 1, 0xaa);
    let file = EvidenceRef::file(generation, FileEntryId("f".repeat(4096))).unwrap();
    let output = ArchivedOutputAssertion {
        assertion: EvidenceRef::assertion(
            AssertionIdentity::new(
                "case",
                "archive",
                format!("evidence-assertion-version-v1-{}", "b".repeat(64)),
            )
            .unwrap(),
        )
        .unwrap(),
        subject: EvidenceRef::artifact(
            file.generation().unwrap().clone(),
            ArtifactId("result".into()),
        )
        .unwrap(),
        fixed_inputs: vec![file],
        relation: LineageRelationKind::ContentDependency,
        ledger_sequence: 1,
    };
    let cost = budget::output(&output);
    assert!(cost > 4096);
    let mut bytes = 0;
    for _ in 0..MAX_ROW_BYTES / cost {
        budget::charge(&mut bytes, cost).unwrap();
    }
    assert!(matches!(
        budget::charge(&mut bytes, cost),
        Err(Error::Limit(budget::EXPANSION_LIMIT))
    ));
}

#[test]
fn registration_replay_rejects_a_truncated_or_extended_spill() {
    let gen = test_gen("case", "source", 1, 0xaa);
    let file = tempfile::tempfile().unwrap();
    let mut spill = VerifiedRegistration {
        storage: VerifiedStorage::Spilled {
            file: RefCell::new(file),
            digest: *blake3::hash(&[]).as_bytes(),
            bytes: 4,
            batch_count: 1,
        },
        count: 1,
        dict_entries: 0,
        raw_ref_uses: 0,
        execution: Some(make_exec(&gen, 1)),
    };
    assert!(matches!(
        spill.visit_batches(&mut |_| panic!("no complete input")),
        Err(Error::Database(DbError::Io(error)))
            if error.kind() == std::io::ErrorKind::UnexpectedEof
    ));
    let mut extended = tempfile::tempfile().unwrap();
    extended.write_all(&[1]).unwrap();
    spill.storage = VerifiedStorage::Spilled {
        file: RefCell::new(extended),
        digest: *blake3::hash(&[]).as_bytes(),
        bytes: 0,
        batch_count: 0,
    };
    spill.count = 0;
    assert!(matches!(
        spill.visit_batches(&mut |_| panic!("empty input")),
        Err(Error::Conflict("archive registration spill"))
    ));
}

#[test]
fn in_memory_registration_creates_zero_temp_files_and_preserves_cross_gen_refs() {
    let dir = tempfile::tempdir().unwrap();
    let (_, finished, expected) = write_sample_records(dir.path(), DEFAULT_IN_MEMORY_BUDGET);
    assert_eq!(count_tmp_files(dir.path()), 0);
    assert!(matches!(finished.storage, VerifiedStorage::InMemory { .. }));
    assert!(
        finished.dict_entries < finished.raw_ref_uses,
        "dictionary should deduplicate shared execution/parent/source refs"
    );
    for _pass in 0..2 {
        let mut seen = Vec::new();
        finished
            .visit_batches(&mut |rows| {
                for row in rows {
                    seen.push((row.subject.clone(), row.fixed_inputs.to_vec()));
                    let outputs = row.historical_outputs.unwrap();
                    assert_eq!(outputs.len(), 1);
                    assert_eq!(outputs[0].subject, *row.subject);
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(seen, expected);
    }
}

#[test]
fn spilled_registration_round_trips_and_rejects_corrupt_dict_bounds_and_duplicates() {
    let dir_mem = tempfile::tempdir().unwrap();
    let dir_spill = tempfile::tempdir().unwrap();
    let (gen, mem, _) = write_sample_records(dir_mem.path(), DEFAULT_IN_MEMORY_BUDGET);
    let (_, spilled, expected) = write_sample_records(dir_spill.path(), 1);
    assert!(matches!(spilled.storage, VerifiedStorage::Spilled { .. }));
    let mut mem_rows = Vec::new();
    mem.visit_batches(&mut |rows| {
        for r in rows {
            mem_rows.push((
                r.subject.clone(),
                r.fixed_inputs.to_vec(),
                r.historical_outputs.unwrap().to_vec(),
            ));
        }
        Ok(())
    })
    .unwrap();
    let mut spill_rows = Vec::new();
    spilled
        .visit_batches(&mut |rows| {
            for r in rows {
                spill_rows.push((
                    r.subject.clone(),
                    r.fixed_inputs.to_vec(),
                    r.historical_outputs.unwrap().to_vec(),
                ));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(spill_rows.len(), expected.len());
    assert_eq!(spill_rows, mem_rows);

    let VerifiedStorage::InMemory { batches, .. } = mem.storage else {
        panic!("expected in-memory");
    };
    let mut encoded = Vec::new();
    codec::encode_in_memory_frame(&mut encoded, &batches[0], &gen).unwrap();
    assert!(codec::decode_frame(&encoded, &gen).is_ok());

    let mut trailing = encoded.clone();
    trailing.push(0x99);
    assert!(matches!(
        codec::decode_frame(&trailing, &gen),
        Err(Error::Conflict("archive registration spill"))
    ));

    // Duplicate dictionary entry (two identical Source tags).
    let dup = [1u8, 2, 0, 0, 0, 1, 0, 0, 0, 3, 3];
    assert!(matches!(
        codec::decode_frame(&dup, &gen),
        Err(Error::Conflict("archive registration dictionary duplicate"))
    ));

    // Out-of-bounds exec dictionary index.
    let mut oob = Vec::new();
    oob.push(1u8);
    oob.extend_from_slice(&2u32.to_le_bytes());
    oob.extend_from_slice(&1u32.to_le_bytes());
    oob.push(3u8);
    oob.push(1u8);
    oob.extend_from_slice(&1u32.to_le_bytes());
    oob.extend_from_slice(b"a");
    oob.extend_from_slice(&99u32.to_le_bytes());
    oob.extend_from_slice(&1u32.to_le_bytes());
    oob.extend_from_slice(&0u16.to_le_bytes());
    oob.push(0u8);
    assert!(matches!(
        codec::decode_frame(&oob, &gen),
        Err(Error::Conflict("archive registration dictionary bounds"))
    ));

    // Invalid historical_parents flag byte (2 instead of 0/1).
    let mut bad_bool = Vec::new();
    bad_bool.push(1u8);
    bad_bool.extend_from_slice(&2u32.to_le_bytes());
    bad_bool.extend_from_slice(&1u32.to_le_bytes());
    bad_bool.push(3u8);
    bad_bool.push(1u8);
    bad_bool.extend_from_slice(&1u32.to_le_bytes());
    bad_bool.extend_from_slice(b"a");
    bad_bool.extend_from_slice(&0u32.to_le_bytes());
    bad_bool.extend_from_slice(&1u32.to_le_bytes());
    bad_bool.extend_from_slice(&1u16.to_le_bytes());
    bad_bool.extend_from_slice(&0u32.to_le_bytes());
    bad_bool.push(2u8);
    bad_bool.push(0u8);
    assert!(matches!(
        codec::decode_frame(&bad_bool, &gen),
        Err(Error::Conflict("archive registration spill"))
    ));

    // Invalid relation byte in output.
    let mut bad_rel = Vec::new();
    bad_rel.push(1u8);
    bad_rel.extend_from_slice(&2u32.to_le_bytes());
    bad_rel.extend_from_slice(&1u32.to_le_bytes());
    bad_rel.push(3u8);
    bad_rel.push(1u8);
    bad_rel.extend_from_slice(&1u32.to_le_bytes());
    bad_rel.extend_from_slice(b"a");
    bad_rel.extend_from_slice(&0u32.to_le_bytes());
    bad_rel.extend_from_slice(&1u32.to_le_bytes());
    bad_rel.extend_from_slice(&0u16.to_le_bytes());
    bad_rel.push(1u8);
    bad_rel.extend_from_slice(&1u16.to_le_bytes());
    bad_rel.extend_from_slice(&0u32.to_le_bytes());
    bad_rel.push(250u8);
    bad_rel.extend_from_slice(&1u64.to_le_bytes());
    bad_rel.push(1u8);
    assert!(matches!(
        codec::decode_frame(&bad_rel, &gen),
        Err(Error::Conflict("archive registration spill"))
    ));
}

#[test]
fn decode_frame_rejects_dictionary_amplification_above_4mib() {
    let gen = test_gen("case", "source", 1, 0xaa);
    let big_id = "f".repeat(4096);
    let mut amp = Vec::new();
    amp.push(1u8);
    amp.extend_from_slice(&2u32.to_le_bytes());
    amp.extend_from_slice(&1u32.to_le_bytes());
    // dict[0] = File(4096-byte local id), dict[1] = Artifact("a")
    amp.push(0u8);
    amp.extend_from_slice(&(big_id.len() as u32).to_le_bytes());
    amp.extend_from_slice(big_id.as_bytes());
    amp.push(1u8);
    amp.extend_from_slice(&1u32.to_le_bytes());
    amp.extend_from_slice(b"a");
    // 1 row referencing dict[0] 1200 times (> 4 MiB materialized while dict is ~8 KiB)
    amp.extend_from_slice(&1u32.to_le_bytes());
    amp.extend_from_slice(&1u32.to_le_bytes());
    amp.extend_from_slice(&1200u16.to_le_bytes());
    for _ in 0..1200 {
        amp.extend_from_slice(&0u32.to_le_bytes());
    }
    amp.extend(std::iter::repeat_n(0u8, 1200));
    amp.push(0u8);
    assert!(matches!(
        codec::decode_frame(&amp, &gen),
        Err(Error::Limit(budget::EXPANSION_LIMIT))
    ));
}
