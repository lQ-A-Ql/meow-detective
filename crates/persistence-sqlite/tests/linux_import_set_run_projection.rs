use persistence_sqlite::{open_in_memory, runner};
use rusqlite::Connection;

const PROJECTION: &str =
    include_str!("../src/migrations/scripts/0086_linux_import_set_run_state.sql");

#[test]
fn upgrading_import_set_states_preserves_every_member_and_foreign_key() {
    let connection = open_in_memory().unwrap();
    for sql in [
        include_str!("../src/migrations/scripts/0001_cases.sql"),
        include_str!("../src/migrations/scripts/0002_data_sources.sql"),
        include_str!("../src/migrations/scripts/0052_linux_import_sets.sql"),
        include_str!("../src/migrations/scripts/0057_import_set_member_metadata_ready.sql"),
    ] {
        connection.execute_batch(sql).unwrap();
    }
    connection
        .execute_batch(
            "INSERT INTO cases(id,name) VALUES('case','Upgrade');
             INSERT INTO data_sources(id,case_id,name,kind,source_path)
             VALUES('source','case','Registered source','raw','registered-source');
             INSERT INTO linux_import_sets(
                 id,case_id,name,root_path,import_state,member_count,ready_count,failed_count,last_error,
                 created_at,updated_at
             ) VALUES('set','case','Evidence set','registered-set','failed',2,1,1,'typed failure','created','updated');
             INSERT INTO linux_import_set_members VALUES
                 ('set',0,'registered-source','raw','source','ready_metadata',NULL),
                 ('set',1,'unavailable-source','raw',NULL,'failed','typed failure');",
        )
        .unwrap();
    let before = members(&connection);
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    connection.execute_batch(PROJECTION).unwrap();
    connection.execute_batch("COMMIT").unwrap();
    assert_eq!(members(&connection), before);
    let set: (String, u32, u32, String, String) = connection
        .query_row(
            "SELECT import_state,ready_count,failed_count,created_at,updated_at
             FROM linux_import_sets WHERE id='set'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        set,
        ("failed".into(), 1, 1, "created".into(), "updated".into())
    );
    assert_eq!(
        connection
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query([])
            .unwrap()
            .next()
            .unwrap()
            .map(|_| ()),
        None
    );
    connection
        .execute("DELETE FROM data_sources WHERE id='source'", [])
        .unwrap();
    assert_eq!(members(&connection)[0].1, None);
    connection
        .execute("DELETE FROM linux_import_sets WHERE id='set'", [])
        .unwrap();
    assert!(members(&connection).is_empty());
}

#[test]
fn production_migrations_accept_partial_and_interrupted_without_unknown_states() {
    let connection = open_in_memory().unwrap();
    runner::run_all(&connection).unwrap();
    connection
        .execute("INSERT INTO cases(id,name) VALUES('case','Projection')", [])
        .unwrap();
    connection
        .execute(
            "INSERT INTO linux_import_sets(id,case_id,name,root_path,member_count)
         VALUES('set','case','Evidence set','registered-set',1)",
            [],
        )
        .unwrap();
    for state in ["partial", "interrupted", "ready", "cancelled"] {
        connection
            .execute(
                "UPDATE linux_import_sets SET import_state=?1 WHERE id='set'",
                [state],
            )
            .unwrap();
    }
    assert!(connection
        .execute(
            "UPDATE linux_import_sets SET import_state='unknown' WHERE id='set'",
            [],
        )
        .is_err());
    assert_eq!(runner::run_all(&connection).unwrap(), 0);
}

fn members(connection: &Connection) -> Vec<(u32, Option<String>, String, Option<String>)> {
    connection
        .prepare(
            "SELECT member_index,data_source_id,import_state,last_error
         FROM linux_import_set_members ORDER BY member_index",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}
