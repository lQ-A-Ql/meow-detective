use super::*;
use crate::BrowserDecryptionStatus;

fn database(sql: &str) -> Vec<u8> {
    let mut connection = Connection::open_in_memory().unwrap();
    connection.execute_batch(sql).unwrap();
    let bytes = connection.serialize("main").unwrap().to_vec();
    bytes
}

fn record_database() -> Vec<u8> {
    database(
        "CREATE TABLE cookies(host_key TEXT,name TEXT,value TEXT,encrypted_value BLOB,
             expires_utc INTEGER,is_secure INTEGER,is_httponly INTEGER,samesite INTEGER);
         INSERT INTO cookies VALUES('example.test','session','plain',NULL,13300000000000001,1,0,1);
         CREATE TABLE logins(origin_url TEXT,username_value TEXT,password_value BLOB,
             date_created INTEGER,times_used INTEGER);
         INSERT INTO logins VALUES('https://example.test/','analyst',NULL,13300000000000001,2);
         CREATE TABLE downloads(id INTEGER PRIMARY KEY,tab_url TEXT,target_path TEXT,start_time INTEGER,total_bytes INTEGER);
         INSERT INTO downloads VALUES(1,'https://example.test/file','download.bin',13300000000000001,4096);",
    )
}

#[test]
fn database_only_and_file_snapshots_reject_writes_and_preserve_input() {
    let bytes =
        database("CREATE TABLE records(id INTEGER PRIMARY KEY); INSERT INTO records VALUES(1)");
    let original = bytes.clone();
    let from_bytes = DatabaseSnapshot::from_bytes(&bytes).unwrap();
    assert_eq!(from_bytes.input_mode(), "databaseOnly");
    assert!(from_bytes
        .connection
        .execute("DELETE FROM records", [])
        .is_err());
    let workspace = tempfile::tempdir().unwrap();
    let snapshot = DatabaseSnapshot::prepare(workspace.path(), &bytes, None, None).unwrap();
    assert!(snapshot
        .connection
        .execute("DELETE FROM records", [])
        .is_err());
    assert_eq!(bytes, original);
    drop(snapshot);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
    assert!(DatabaseSnapshot::from_bytes(b"invalid").is_err());
}

#[test]
fn typed_record_visitors_preserve_cookie_password_and_download_values() {
    let bytes = record_database();
    let mut database = DatabaseSnapshot::from_bytes(&bytes).unwrap();
    let cancel = AtomicBool::new(false);
    let mut cookies = Vec::new();
    database
        .visit_cookies(BrowserFamily::Chromium, None, &cancel, |row| {
            cookies.push(row);
            Ok::<(), BrowserError>(())
        })
        .unwrap();
    assert_eq!(cookies.len(), 1);
    assert_eq!(cookies[0].value_preview.as_deref(), Some("plain"));
    assert_eq!(
        cookies[0].decryption_status,
        BrowserDecryptionStatus::Plaintext
    );
    let mut passwords = Vec::new();
    database
        .visit_chromium_passwords("Chrome", Some("Default"), None, &cancel, |row| {
            passwords.push(row);
            Ok::<(), BrowserError>(())
        })
        .unwrap();
    assert_eq!(passwords.len(), 1);
    assert_eq!(passwords[0].username, "analyst");
    assert_eq!(passwords[0].browser, "Chrome");
    assert_eq!(passwords[0].profile.as_deref(), Some("Default"));
    let mut downloads = Vec::new();
    database
        .visit_chromium_downloads(&cancel, |row| {
            downloads.push(row);
            Ok::<(), BrowserError>(())
        })
        .unwrap();
    assert_eq!(downloads.len(), 1);
    assert_eq!(downloads[0].target_path.as_deref(), Some("download.bin"));
    assert_eq!(downloads[0].url_source, "downloads.tab_url");
    assert_eq!(downloads[0].raw_start, Some(13300000000000001));
}

#[test]
fn typed_firefox_cookie_visitor_preserves_unsupported_nss_status() {
    let bytes = database(
        "CREATE TABLE moz_cookies(baseDomain TEXT,name TEXT,value TEXT,expiry INTEGER);
         INSERT INTO moz_cookies VALUES('example.test','session','',1700000000)",
    );
    let mut database = DatabaseSnapshot::from_bytes(&bytes).unwrap();
    let mut seen = 0;
    database
        .visit_cookies(
            BrowserFamily::Firefox,
            None,
            &AtomicBool::new(false),
            |row| {
                seen += 1;
                assert_eq!(row.domain, "example.test");
                assert_eq!(row.decryption_status, BrowserDecryptionStatus::Unavailable);
                assert_eq!(
                    row.decryption_detail.as_deref(),
                    Some("Firefox NSS decryption is not configured")
                );
                Ok::<(), BrowserError>(())
            },
        )
        .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn typed_record_visitors_stop_on_cancellation_and_preserve_sink_errors() {
    let bytes = record_database();
    let mut database = DatabaseSnapshot::from_bytes(&bytes).unwrap();
    assert!(matches!(
        database.visit_cookies(
            BrowserFamily::Chromium,
            None,
            &AtomicBool::new(true),
            |_| Ok::<(), ()>(())
        ),
        Err(VisitError::Parser(BrowserError::Cancelled))
    ));
    assert!(matches!(
        database.visit_chromium_passwords("Chrome", None, None, &AtomicBool::new(true), |_| Ok::<
            (),
            (),
        >(
            ()
        )),
        Err(VisitError::Parser(BrowserError::Cancelled))
    ));
    assert!(matches!(
        database.visit_cookies(
            BrowserFamily::Chromium,
            None,
            &AtomicBool::new(false),
            |_| Err("cookie sink")
        ),
        Err(VisitError::Sink("cookie sink"))
    ));
    assert!(matches!(
        database.visit_chromium_passwords("Chrome", None, None, &AtomicBool::new(false), |_| Err(
            "password sink"
        )),
        Err(VisitError::Sink("password sink"))
    ));
}
