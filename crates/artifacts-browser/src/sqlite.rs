use crate::{
    chromium::downloads::DownloadRow,
    history::{BrowserFamily, HistoryRow, VisitError},
    BrowserCookie, BrowserError, BrowserPassword, BrowserSecretDecryptor, Result,
};
use rusqlite::{serialize::OwnedData, Connection, OpenFlags};
use std::{
    io::Write,
    path::Path,
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const MAX_DATABASE_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_WAL_BYTES: usize = 64 * 1024 * 1024;

/// The SQLite-deserialization buffer and its connection are owned by SQLite.
/// WAL journal markers are normalized only in this derived, DB-only image,
/// as required by sqlite3_deserialize; the caller's bytes remain unchanged.
pub(crate) fn open_sqlite_from_bytes(bytes: &[u8]) -> Result<Connection> {
    if bytes.len() < 100 {
        return Err(BrowserError::Parse("database header is truncated".into()));
    }
    if bytes.len() > MAX_DATABASE_BYTES {
        return Err(BrowserError::InputLimit);
    }
    let capacity = bytes
        .len()
        .checked_add(32)
        .ok_or(BrowserError::InputLimit)?;
    // SAFETY: The requested bounded allocation is used only through its uniquely owned pointer.
    let ptr =
        NonNull::new(unsafe { rusqlite::ffi::sqlite3_malloc64(capacity as u64) }.cast::<u8>())
            .ok_or(BrowserError::Allocation)?;
    // SAFETY: SQLite allocated capacity writable bytes; the input does not alias that new allocation.
    let target = unsafe { std::slice::from_raw_parts_mut(ptr.as_ptr(), capacity) };
    target.fill(0);
    target[..bytes.len()].copy_from_slice(bytes);
    if bytes.starts_with(b"SQLite format 3\0") && bytes[18] == 2 && bytes[19] == 2 {
        target[18] = 1;
        target[19] = 1;
    }
    // SAFETY: ptr was allocated by sqlite3_malloc64 and ownership transfers to OwnedData.
    let data = unsafe { OwnedData::from_raw_nonnull(ptr, bytes.len()) };
    let mut connection = Connection::open_in_memory()?;
    connection.deserialize("main", data, true)?;
    configure(&mut connection)?;
    Ok(connection)
}

pub struct DatabaseSnapshot {
    connection: Connection,
    _files: Option<tempfile::TempDir>,
    wal_included: bool,
}

impl DatabaseSnapshot {
    /// Open a bounded, read-only database-only copy without exposing SQLite handles.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            connection: open_sqlite_from_bytes(bytes)?,
            _files: None,
            wal_included: false,
        })
    }

    pub fn prepare(
        parent: &Path,
        bytes: &[u8],
        wal: Option<&[u8]>,
        shm: Option<&[u8]>,
    ) -> Result<Self> {
        if bytes.len() > MAX_DATABASE_BYTES
            || wal.is_some_and(|bytes| bytes.len() > MAX_WAL_BYTES)
            || shm.is_some_and(|bytes| bytes.len() > 8 * 1024 * 1024)
        {
            return Err(BrowserError::InputLimit);
        }
        std::fs::create_dir_all(parent)?;
        let files = tempfile::Builder::new()
            .prefix("browser-")
            .tempdir_in(parent)?;
        write(&files.path().join("snapshot.sqlite"), bytes)?;
        if let Some(bytes) = wal {
            write(&files.path().join("snapshot.sqlite-wal"), bytes)?;
        }
        if let Some(bytes) = shm {
            write(&files.path().join("snapshot.sqlite-shm"), bytes)?;
        }
        let mut connection = Connection::open_with_flags(
            files.path().join("snapshot.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure(&mut connection)?;
        connection.execute_batch("BEGIN")?;
        connection.query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
            row.get::<_, i64>(0)
        })?;
        Ok(Self {
            connection,
            _files: Some(files),
            wal_included: wal.is_some(),
        })
    }

    pub fn visit_history<E>(
        &mut self,
        family: BrowserFamily,
        cancel: &AtomicBool,
        visit: impl FnMut(HistoryRow) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), VisitError<E>> {
        crate::history::visit_history(&mut self.connection, family, cancel, visit)
    }

    pub fn visit_chromium_downloads<E>(
        &mut self,
        cancel: &AtomicBool,
        visit: impl FnMut(DownloadRow) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), VisitError<E>> {
        crate::chromium::downloads::visit_downloads(&mut self.connection, cancel, visit)
    }

    pub fn visit_cookies<E>(
        &mut self,
        family: BrowserFamily,
        decryptor: Option<&dyn BrowserSecretDecryptor>,
        cancel: &AtomicBool,
        mut visit: impl FnMut(BrowserCookie) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), VisitError<E>> {
        ensure_not_cancelled(cancel)?;
        let cookies = match family {
            BrowserFamily::Firefox => {
                crate::firefox::parse_firefox_cookies_from_connection(&self.connection)?
            }
            BrowserFamily::Chromium => {
                crate::chromium::cookies::parse_chrome_cookies_from_connection(
                    &self.connection,
                    decryptor,
                )?
            }
        };
        for cookie in cookies {
            ensure_not_cancelled(cancel)?;
            visit(cookie).map_err(VisitError::Sink)?;
        }
        Ok(())
    }

    pub fn visit_chromium_passwords<E>(
        &mut self,
        browser: &str,
        profile: Option<&str>,
        decryptor: Option<&dyn BrowserSecretDecryptor>,
        cancel: &AtomicBool,
        mut visit: impl FnMut(BrowserPassword) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), VisitError<E>> {
        ensure_not_cancelled(cancel)?;
        for password in crate::chromium::parse_chrome_passwords_from_connection(
            &self.connection,
            browser,
            profile,
            decryptor,
        )? {
            ensure_not_cancelled(cancel)?;
            visit(password).map_err(VisitError::Sink)?;
        }
        Ok(())
    }

    pub fn input_mode(&self) -> &'static str {
        if self.wal_included {
            "databaseWithWal"
        } else {
            "databaseOnly"
        }
    }
}

fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(BrowserError::Cancelled)
    } else {
        Ok(())
    }
}

fn configure(connection: &mut Connection) -> Result<()> {
    connection.busy_timeout(Duration::from_millis(50))?;
    connection.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-8192;")?;
    refresh_query_budget(connection);
    Ok(())
}

pub(crate) fn refresh_query_budget(connection: &mut Connection) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let _ = connection.progress_handler(1000, Some(move || Instant::now() >= deadline));
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}

pub(crate) fn table_exists(connection: &Connection, table: &str) -> Result<bool> {
    Ok(connection.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name=?1",
        [table],
        |row| row.get::<_, i64>(0),
    )? != 0)
}

pub(crate) fn table_columns(connection: &Connection, table: &str) -> Result<Vec<String>> {
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let columns = statement.query_map([table], |row| row.get::<_, String>(0))?;
    columns
        .collect::<std::result::Result<_, _>>()
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "../tests/unit/sqlite.rs"]
mod tests;
