#[test]
fn lineage_reference_binding_dispatches_without_a_temporary_tree() {
    let conn = crate::connection::open_in_memory().unwrap();
    super::run_all(&conn).unwrap();
    let mut statement = conn
        .prepare("EXPLAIN INSERT INTO lineage_evidence_refs VALUES ('c','id','file','{}')")
        .unwrap();
    let mut rows = statement.query([]).unwrap();
    let mut within_binding = false;
    let mut found = false;
    while let Some(row) = rows.next().unwrap() {
        let address: i64 = row.get(0).unwrap();
        let opcode: String = row.get(1).unwrap();
        if address == 0 {
            let label: Option<String> = row.get(5).unwrap();
            within_binding = label
                .as_deref()
                .is_some_and(|label| label.ends_with("TRIGGER lineage_reference_insert_binding"));
            found |= within_binding;
        }
        if within_binding {
            assert_ne!(opcode, "OpenEphemeral");
        }
    }
    assert!(found);
}
