use super::*;
use domain::{evidence_lineage::GenerationRef, structure::SourceRevisionRef, FileEntryId};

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
fn archive_file_output_probe_respects_case_required_links_and_chunk_boundary() {
    use super::{required_output_subjects, OUTPUT_QUERY_SUBJECTS};
    use rusqlite::{params, Connection};
    use std::collections::HashSet;

    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE evidence_support_links (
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
    assert_eq!(
        required_output_subjects(&conn, "case", &ids).unwrap(),
        HashSet::from([ids[0].clone(), last.clone()]),
    );
    assert!(required_output_subjects(&conn, "case", &[])
        .unwrap()
        .is_empty());
}
