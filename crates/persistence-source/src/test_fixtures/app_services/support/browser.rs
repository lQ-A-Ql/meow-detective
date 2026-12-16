//! Browser input evidence used by downstream pipeline tests.
use persistence_sqlite::DbResult;
use std::path::Path;

pub struct ChromiumVisit<'a> {
    pub id: i64,
    pub url: &'a str,
    pub title: &'a str,
    pub visit_count: i64,
    pub visit_time: i64,
}

pub fn create_chromium_history(path: &Path, visits: &[ChromiumVisit<'_>]) -> DbResult<()> {
    let mut conn = rusqlite::Connection::open(path)?;
    conn.execute_batch("CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_time INTEGER); CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER);")?;
    let tx = conn.transaction()?;
    for visit in visits {
        tx.execute(
            "INSERT INTO urls VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params![
                visit.id,
                visit.url,
                visit.title,
                visit.visit_count,
                visit.visit_time
            ],
        )?;
        tx.execute(
            "INSERT INTO visits VALUES(?1,?1,?2)",
            rusqlite::params![visit.id, visit.visit_time],
        )?;
    }
    tx.commit()?;
    Ok(())
}
