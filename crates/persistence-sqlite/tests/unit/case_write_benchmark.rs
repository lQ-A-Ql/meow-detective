use std::time::Instant;

use rusqlite::{params, Connection};

#[test]
#[ignore = "explicit SQLite write benchmark"]
fn topology_and_mapping_write_cost() {
    let mut db = crate::connection::open_in_memory().unwrap();
    super::run_all(&db).unwrap();
    for kind in ["table", "index", "view", "trigger"] {
        let count: usize = db
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type=?1 AND name NOT LIKE 'sqlite_%'",
                [kind],
                |r| r.get(0),
            )
            .unwrap();
        println!("{kind}={count}");
    }
    db.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','Benchmark');
         INSERT INTO data_sources(id,case_id,name,kind,source_path)
         VALUES('disk','case','Disk','raw','disk.raw'),('aux','case','Aux','raw','aux.raw');
         INSERT INTO storage_objects(id,case_id,object_kind,name)
         VALUES('array','case','md_raid','Array');",
    )
    .unwrap();
    seed_snapshots(&mut db);
    time_writes(&mut db, "judgments", 1000, |conn, i| {
        conn.execute(
            "INSERT INTO topology_judgments(case_id,scope_id,snapshot_id,source_id,target_id,role,
                 decision,actor,reason,previous_event)
             VALUES('case',?1,?2,'disk','vm','hosts','confirm','examiner','review',?3)",
            params![i % 10, 990 + i % 10, (i >= 10).then(|| i - 9)],
        )
        .unwrap();
    });
    time_writes(&mut db, "revisions", 10_000, |conn, i| {
        conn.execute(
            "INSERT INTO source_revisions(case_id,source_id,revision,content_json)
             VALUES('case','disk',?1,json_object('logicalSize',?1))",
            [i + 1],
        )
        .unwrap();
    });
    assert_eq!(
        count(&db, "SELECT count(*) FROM topology_snapshot_heads"),
        0
    );
    assert_eq!(count(&db, "SELECT count(*) FROM source_revisions"), 10_000);
    assert_eq!(count(&db, "SELECT count(*) FROM topology_judgments"), 1000);
    db.execute(
        "INSERT INTO source_revisions(case_id,source_id,revision,content_json)
         VALUES('case','aux',1,'{}')",
        [],
    )
    .unwrap();
    time_versions(&mut db, "versions_with_conflict_lookup", false);
    time_versions(&mut db, "two_parent_versions_with_conflict_lookup", true);
    assert_eq!(
        count(&db, "SELECT count(*) FROM storage_object_versions"),
        2000
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
}

fn time_versions(db: &mut Connection, label: &str, two_parents: bool) {
    time_writes(db, label, 1000, |conn, i| {
        let id = if two_parents { i + 1000 } else { i };
        let disk = serde_json::json!({"caseId":"case","sourceId":"disk","revision":i+1});
        let (acquisitions, parents) = if two_parents {
            (
                r#"["aux","disk"]"#,
                serde_json::json!([{"caseId":"case","sourceId":"aux","revision":1}, disk]),
            )
        } else {
            (r#"["disk"]"#, serde_json::json!([disk]))
        };
        conn.execute(
            "INSERT INTO storage_object_versions(id,case_id,storage_object_id,native_object_id_json,
                 adapter_version,policy_version,mapping_digest,acquisition_ids_json,
                 parent_source_revisions_json,native_versions_json,consistency,version_kind)
             VALUES(?1,'case','array','{}','md','policy',printf('%064x',?1),?2,
                 ?3,'[1]','coherent','derived_output')",
            params![id, acquisitions, parents.to_string()],
        )
        .unwrap();
        let conflict: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM storage_mapping_conflicts WHERE id=?1)",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!conflict);
    });
}

fn seed_snapshots(db: &mut Connection) {
    time_writes(db, "snapshots", 1000, |conn, i| {
        conn.execute(
            "INSERT INTO topology_snapshots(id,case_id,scope_id,kind,name,members,relations)
             VALUES(?1,'case',?1%10,'pve','Cluster',
               json_array(json_object('sourceId','disk','role','host','revision',1)),
               json_array(json_object('sourceId','disk','targetId','vm','role','hosts')))",
            [i],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO topology_snapshot_heads(case_id,scope_id,snapshot_id)
             VALUES('case',?1%10,?1) ON CONFLICT(case_id,scope_id)
             DO UPDATE SET snapshot_id=excluded.snapshot_id",
            [i],
        )
        .unwrap();
    });
    assert_eq!(count(db, "SELECT count(*) FROM topology_snapshots"), 1000);
    assert_eq!(
        count(db, "SELECT count(*) FROM topology_snapshot_heads"),
        10
    );
}

fn time_writes(
    db: &mut Connection,
    label: &str,
    rows: usize,
    mut write: impl FnMut(&Connection, usize),
) {
    let start = Instant::now();
    let tx = db.transaction().unwrap();
    for index in 0..rows {
        write(&tx, index);
    }
    tx.commit().unwrap();
    println!("{label} rows={rows} elapsed={:?}", start.elapsed());
}

fn count(db: &Connection, sql: &str) -> usize {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}
