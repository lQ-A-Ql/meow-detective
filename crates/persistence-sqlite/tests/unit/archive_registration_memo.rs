use super::*;
use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};

fn file(id: &str) -> EvidenceRef {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    EvidenceRef::file(
        GenerationRef::new(source, "a".repeat(64)).unwrap(),
        FileEntryId(id.to_owned()),
    )
    .unwrap()
}

#[test]
fn registration_reuses_exact_parent_reads_without_crossing_transaction_scope() {
    let parent = file("file");
    let mut reads = 0;
    for _ in 0..2 {
        let mut memo = RegistrationLookup::new(10);
        for _ in 0..10_000 {
            assert!(memo
                .get(&parent, |_| {
                    reads += 1;
                    Ok(true)
                })
                .unwrap());
        }
    }
    assert_eq!(reads, 2);
}

#[test]
fn registration_does_not_cache_failures_or_exceed_the_entry_cap() {
    let a = file("a");
    let b = file("b");
    let mut memo = RegistrationLookup::new(1);
    assert!(memo
        .get(&a, |_| Err(LineageRepoError::Conflict("reference body")))
        .is_err());
    assert!(memo.get(&a, |_| Ok(true)).unwrap());
    assert!(!memo.get(&b, |_| Ok(false)).unwrap());
    assert!(!memo
        .get(&b, |_| panic!("recent entry should be cached"))
        .unwrap());
    assert_eq!(memo.entries.len(), 1);
    assert!(!memo.get(&a, |_| Ok(false)).unwrap());
}

#[test]
fn archive_output_candidates_collects_subjects_and_same_generation_file_parents() {
    use crate::repositories::ArchiveRegistrationInput;
    use domain::ArtifactId;
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    let generation = GenerationRef::new(source.clone(), "a".repeat(64)).unwrap();
    let other_gen = GenerationRef::new(source, "b".repeat(64)).unwrap();
    let subject = EvidenceRef::artifact(generation.clone(), ArtifactId("art-1".into())).unwrap();
    let same_gen_file = EvidenceRef::file(generation.clone(), FileEntryId("f-1".into())).unwrap();
    let other_gen_file = EvidenceRef::file(other_gen, FileEntryId("f-2".into())).unwrap();
    let fixed_inputs = [same_gen_file.clone(), other_gen_file];
    let historical = [true, false];
    let batch = [ArchiveRegistrationInput {
        execution_subject: &subject,
        subject: &subject,
        fixed_inputs: &fixed_inputs,
        historical_parents: &historical,
        historical_outputs: None,
    }];
    let got: std::collections::HashSet<_> = archive_output_candidates("case", &generation, &batch)
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(
        got,
        std::collections::HashSet::from([
            subject.canonical_id_str(),
            same_gen_file.canonical_id_str(),
        ])
    );
    assert!(archive_output_candidates("other-case", &generation, &batch).is_err());
}

#[test]
fn archive_file_output_probe_respects_case_required_links_and_chunk_boundary() {
    use super::{registration_batch, OUTPUT_QUERY_SUBJECTS};
    use rusqlite::{params, Connection};
    use std::collections::HashSet;

    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE lineage_evidence_refs (
            case_id TEXT, ref_id TEXT, reference_json TEXT NOT NULL,
            PRIMARY KEY(case_id,ref_id)
         );
         CREATE TABLE evidence_support_links (
            case_id TEXT, subject_ref_id TEXT, required INTEGER
         );
         CREATE INDEX idx_evidence_support_links_required_subject
            ON evidence_support_links(case_id, subject_ref_id) WHERE required=1;",
    )
    .unwrap();
    let ids: Vec<_> = (0..=OUTPUT_QUERY_SUBJECTS)
        .map(|i| format!("file-{i}"))
        .collect();
    let last = ids.last().unwrap();
    let sql = "INSERT INTO evidence_support_links VALUES (?1, ?2, ?3)";
    for (case, id, required) in [
        ("case", &ids[0], 1),
        ("case", &ids[0], 1),
        ("case", last, 1),
        ("case", &ids[1], 0),
        ("other", &ids[2], 1),
    ] {
        conn.execute(sql, params![case, id, required]).unwrap();
    }
    let parent = file("published");
    let id = parent.canonical_id_str();
    let mut keys: Vec<_> = ids.iter().map(String::as_str).collect();
    keys.push(id);
    let insert = "INSERT INTO lineage_evidence_refs VALUES(?1,?2,?3)";
    conn.execute(insert, params!["other", id, "unrelated"])
        .unwrap();
    for boundary in [255, 256, 257] {
        let batch = registration_batch(&conn, "case", &keys[..boundary]).unwrap();
        assert!(batch.references.is_empty());
        assert_eq!(batch.outputs.contains(last), boundary == 257);
    }
    let batch = registration_batch(&conn, "case", &keys).unwrap();
    assert_eq!(batch.outputs, HashSet::from([ids[0].clone(), last.clone()]));
    assert!(batch.references.is_empty());
    conn.execute(
        insert,
        params!["case", id, serde_json::to_string(&parent).unwrap()],
    )
    .unwrap();
    let batch = registration_batch(&conn, "case", &keys).unwrap();
    assert_eq!(batch.references.get(id), Some(&parent));
    assert!(!batch.outputs.contains(id));
    conn.execute(
        insert,
        params!["case", last, serde_json::to_string(&parent).unwrap()],
    )
    .unwrap();
    assert!(matches!(
        registration_batch(&conn, "case", &keys),
        Err(LineageRepoError::Conflict("reference identity"))
    ));
    assert!(registration_batch(&conn, "case", &[])
        .unwrap()
        .outputs
        .is_empty());
}

#[test]
fn archive_history_uses_source_revision_and_watermark_without_crossing_cache_scope() {
    use rusqlite::{params, Connection};
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE lineage_archives (
            case_id TEXT, intent_id TEXT, ledger_sequence INTEGER, manifest_sha256 TEXT,
            archive_sha256 TEXT, fact_count INTEGER, source_id TEXT, source_revision INTEGER,
            kind TEXT
         );
         CREATE INDEX lineage_archives_by_source
            ON lineage_archives(case_id,source_id,source_revision,ledger_sequence);
         CREATE TABLE forensic_ledger (
            case_id TEXT, sequence INTEGER, action TEXT, resource_id TEXT, details TEXT
         );",
    )
    .unwrap();
    for seq in 1..=300 {
        let (case, source, revision) = match seq {
            1 | 2 | 299 => ("case", "target", 1),
            3 => ("case", "target", 2),
            4 => ("other", "target", 1),
            _ => ("case", "noise", 1),
        };
        let intent = format!("intent-{seq}");
        let seal = ArchiveSeal {
            manifest: "manifest".into(),
            storage_key: "key".into(),
            root: "root".into(),
            index_digest: "digest".into(),
            receipt_id: "receipt".into(),
            count: 1,
            source_id: source.into(),
            revision,
            kind: "namespace".into(),
            prior_sequence: 0,
        };
        conn.execute(
            "INSERT INTO lineage_archives VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                case,
                intent,
                seq,
                seal.manifest,
                seal.root,
                seal.count,
                source,
                revision,
                seal.kind
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO forensic_ledger VALUES (?1,?2,'lineage.archive.publish',?3,?4)",
            params![case, seq, intent, serde_json::to_string(&seal).unwrap()],
        )
        .unwrap();
    }
    let repo = EvidenceLineageRepo::<crate::ReadOnly>::from_conn(&conn);
    let ids = |items: &[Registration]| items.iter().map(|r| r.sequence).collect::<Vec<_>>();
    assert_eq!(repo.archives("case", u64::MAX).unwrap().len(), 299);
    assert_eq!(
        ids(&repo.archives_for_source("case", "target", 1, 298).unwrap()),
        [1, 2]
    );
    assert_eq!(
        ids(&repo
            .cached_archives_in_scope("case", Some(("target", 1)), 300)
            .unwrap()),
        [1, 2, 299]
    );
    assert_eq!(
        ids(&repo
            .cached_archives_in_scope("case", Some(("target", 2)), 300)
            .unwrap()),
        [3]
    );
    assert_eq!(
        ids(&repo
            .cached_archives_in_scope("other", Some(("target", 1)), 300)
            .unwrap()),
        [4]
    );
    // A selected registration without its audit entry is still an error.
    conn.execute(
        "DELETE FROM forensic_ledger WHERE case_id='case' AND sequence=2",
        [],
    )
    .unwrap();
    assert!(repo
        .cached_archives_in_scope("case", Some(("target", 1)), 300)
        .is_err());
}
