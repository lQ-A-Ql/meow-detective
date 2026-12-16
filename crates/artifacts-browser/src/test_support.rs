//! Typed SQLite evidence fixtures for cross-crate parser regression tests.

use crate::{history::BrowserFamily, Result};
use rusqlite::{params, Connection};
use std::path::Path;

pub struct HistoryUrl<'a> {
    pub id: i64,
    pub url: Option<&'a str>,
    pub title: Option<&'a str>,
    pub visit_count: i64,
    pub raw_time: Option<i64>,
}

pub struct HistoryVisit {
    pub id: i64,
    pub url_id: i64,
    pub raw_time: Option<i64>,
}

pub struct ChromiumDownload<'a> {
    pub id: i64,
    pub url: &'a str,
    pub target_path: &'a str,
    pub raw_start: i64,
    pub total_bytes: i64,
}

pub fn chromium_history_bytes(
    urls: &[HistoryUrl<'_>],
    visits: &[HistoryVisit],
    downloads: &[ChromiumDownload<'_>],
) -> Result<Vec<u8>> {
    let mut connection = Connection::open_in_memory()?;
    populate_history(&connection, BrowserFamily::Chromium, urls, visits)?;
    insert_downloads(&connection, downloads)?;
    let bytes = connection.serialize("main")?.to_vec();
    Ok(bytes)
}

pub fn firefox_history_bytes(urls: &[HistoryUrl<'_>], visits: &[HistoryVisit]) -> Result<Vec<u8>> {
    let mut connection = Connection::open_in_memory()?;
    populate_history(&connection, BrowserFamily::Firefox, urls, visits)?;
    let bytes = connection.serialize("main")?.to_vec();
    Ok(bytes)
}

pub fn empty_database_bytes() -> Result<Vec<u8>> {
    let mut connection = Connection::open_in_memory()?;
    connection.execute_batch("CREATE TABLE unrelated(id INTEGER PRIMARY KEY)")?;
    let bytes = connection.serialize("main")?.to_vec();
    Ok(bytes)
}

/// Build the fixed two-table SQLite image used by document-preview regressions.
pub fn document_sqlite_image() -> Result<Vec<u8>> {
    let mut connection = Connection::open_in_memory()?;
    connection.execute_batch(
        "CREATE TABLE logins(id INTEGER PRIMARY KEY, url TEXT, username TEXT, note BLOB);
         INSERT INTO logins(url, username, note) VALUES
           ('http://3w.jlzb.vip/login', 'admin', X'0102'),
           ('https://example.com', 'alice', NULL);
         CREATE TABLE meta(key TEXT, value TEXT);
         INSERT INTO meta VALUES ('schema', '1');",
    )?;
    let bytes = connection.serialize("main")?.to_vec();
    Ok(bytes)
}

/// Owns a live fixture writer so committed WAL frames remain available to copy.
pub struct ChromiumHistoryWal {
    connection: Connection,
    files: tempfile::TempDir,
}

impl ChromiumHistoryWal {
    pub fn create(parent: &Path, urls: &[HistoryUrl<'_>], visits: &[HistoryVisit]) -> Result<Self> {
        let files = tempfile::Builder::new()
            .prefix("browser-fixture-")
            .tempdir_in(parent)?;
        let connection = Connection::open(files.path().join("History"))?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")?;
        populate_history(&connection, BrowserFamily::Chromium, urls, visits)?;
        Ok(Self { connection, files })
    }

    pub fn checkpoint(&self) -> Result<()> {
        self.connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        Ok(())
    }

    pub fn append_visits(&self, visits: &[HistoryVisit]) -> Result<()> {
        insert_visits(&self.connection, BrowserFamily::Chromium, visits)
    }

    pub fn database_bytes(&self) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.files.path().join("History"))?)
    }

    pub fn wal_bytes(&self) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.files.path().join("History-wal"))?)
    }
}

fn populate_history(
    connection: &Connection,
    family: BrowserFamily,
    urls: &[HistoryUrl<'_>],
    visits: &[HistoryVisit],
) -> Result<()> {
    let (schema, insert) = match family {
        BrowserFamily::Chromium => (
            "CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_time INTEGER);
             CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER);",
            "INSERT INTO urls VALUES(?1,?2,?3,?4,?5)",
        ),
        BrowserFamily::Firefox => (
            "CREATE TABLE moz_places(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_date INTEGER);
             CREATE TABLE moz_historyvisits(id INTEGER PRIMARY KEY,place_id INTEGER,visit_date INTEGER);",
            "INSERT INTO moz_places VALUES(?1,?2,?3,?4,?5)",
        ),
    };
    connection.execute_batch(schema)?;
    let mut statement = connection.prepare(insert)?;
    for url in urls {
        statement.execute(params![
            url.id,
            url.url,
            url.title,
            url.visit_count,
            url.raw_time
        ])?;
    }
    insert_visits(connection, family, visits)
}

fn insert_visits(
    connection: &Connection,
    family: BrowserFamily,
    visits: &[HistoryVisit],
) -> Result<()> {
    let sql = match family {
        BrowserFamily::Chromium => "INSERT INTO visits VALUES(?1,?2,?3)",
        BrowserFamily::Firefox => "INSERT INTO moz_historyvisits VALUES(?1,?2,?3)",
    };
    let transaction = connection.unchecked_transaction()?;
    {
        let mut statement = transaction.prepare(sql)?;
        for visit in visits {
            statement.execute(params![visit.id, visit.url_id, visit.raw_time])?;
        }
    }
    transaction.commit()?;
    Ok(())
}

fn insert_downloads(connection: &Connection, downloads: &[ChromiumDownload<'_>]) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE downloads(id INTEGER PRIMARY KEY,tab_url TEXT,target_path TEXT,start_time INTEGER,total_bytes INTEGER)",
    )?;
    let mut statement = connection.prepare("INSERT INTO downloads VALUES(?1,?2,?3,?4,?5)")?;
    for download in downloads {
        statement.execute(params![
            download.id,
            download.url,
            download.target_path,
            download.raw_start,
            download.total_bytes,
        ])?;
    }
    Ok(())
}
