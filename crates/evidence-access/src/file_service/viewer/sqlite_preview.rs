//! Bounded document previews of evidence SQLite images.
//!
//! The input is copied into a read-only in-memory database. No evidence path,
//! connection, or arbitrary SQL is exposed through this parser's public API.

use domain::evidence_io::{DocumentPreview, DocumentSection, DocumentTable};
use rusqlite::{serialize::OwnedData, Connection};
use std::ptr::NonNull;

const MAX_SQLITE_TABLES: usize = 20;
const MAX_SQLITE_ROWS: usize = 50;
const MAX_LINE_CHARS: usize = 300;

#[derive(Debug, thiserror::Error)]
pub(super) enum SqlitePreviewError {
    #[error("SQLite header is invalid")]
    InvalidHeader,
    #[error("SQLite preview is too large")]
    InputTooLarge,
    #[error("SQLite memory allocation failed")]
    Allocation,
    #[error("sqlite parse error: {0}")]
    Parse(String),
}

/// Preview at most 20 non-internal tables and 50 rows per table from an image.
///
/// Cell values and rendered rows are trimmed and limited to 300 characters.
/// Table failures become warnings; an unreadable database returns a typed error.
pub(super) fn preview_sqlite_document(bytes: &[u8]) -> Result<DocumentPreview, SqlitePreviewError> {
    let conn = open_sqlite_in_memory(bytes)?;
    let mut statement = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             ORDER BY name LIMIT ?1",
        )
        .map_err(sqlite_error)?;
    let tables = statement
        .query_map([(MAX_SQLITE_TABLES + 1) as i64], |row| {
            row.get::<_, String>(0)
        })
        .map_err(sqlite_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sqlite_error)?;
    let mut truncated = tables.len() > MAX_SQLITE_TABLES;
    let tables = &tables[..tables.len().min(MAX_SQLITE_TABLES)];

    let mut sections = Vec::new();
    let mut warnings = Vec::new();
    for table in tables {
        match sqlite_table_section(&conn, table) {
            Ok((section, rows_truncated)) => {
                truncated |= rows_truncated;
                if rows_truncated {
                    warnings.push(format!(
                        "table {table}: row preview limited to {MAX_SQLITE_ROWS} rows"
                    ));
                }
                sections.push(section);
            }
            Err(error) => warnings.push(format!("table {table}: {error}")),
        }
    }
    Ok(DocumentPreview {
        kind: "sqlite".to_string(),
        summary: format!("{} tables", tables.len()),
        sections,
        truncated,
        warnings,
    })
}

fn open_sqlite_in_memory(bytes: &[u8]) -> Result<Connection, SqlitePreviewError> {
    const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";
    if bytes.len() < 100 || !bytes.starts_with(SQLITE_HEADER) {
        return Err(SqlitePreviewError::InvalidHeader);
    }
    let allocation_size =
        u64::try_from(bytes.len()).map_err(|_| SqlitePreviewError::InputTooLarge)?;
    // SAFETY: sqlite3_malloc64 returns SQLite-owned storage suitable for
    // OwnedData. The checked non-null allocation is initialized with exactly
    // bytes.len() bytes before ownership is transferred to rusqlite.
    let allocation = unsafe { rusqlite::ffi::sqlite3_malloc64(allocation_size) }.cast::<u8>();
    let allocation = NonNull::new(allocation).ok_or(SqlitePreviewError::Allocation)?;
    // SAFETY: source and destination are valid for bytes.len() bytes and do
    // not overlap; the destination was allocated immediately above.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), allocation.as_ptr(), bytes.len());
    }
    // SAFETY: allocation came from sqlite3_malloc64 and ownership is moved
    // exactly once into OwnedData.
    let data = unsafe { OwnedData::from_raw_nonnull(allocation, bytes.len()) };
    let mut connection = Connection::open_in_memory().map_err(sqlite_error)?;
    connection
        .deserialize("main", data, true)
        .map_err(sqlite_error)?;
    Ok(connection)
}

fn sqlite_table_section(
    conn: &Connection,
    table: &str,
) -> Result<(DocumentSection, bool), rusqlite::Error> {
    let quoted = format!("\"{}\"", table.replace('"', "\"\""));
    let columns = conn
        .prepare(&format!("PRAGMA table_info({quoted})"))?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines = vec![columns.join(" | ")];
    let mut statement = conn.prepare(&format!("SELECT * FROM {quoted} LIMIT ?1"))?;
    let width = columns.len();
    let rows = statement.query_map([(MAX_SQLITE_ROWS + 1) as i64], |row| {
        let cells = (0..width)
            .map(|index| match row.get_ref(index) {
                Ok(value) => bounded_line(&render_sqlite_value(value)),
                Err(_) => "?".to_string(),
            })
            .collect::<Vec<_>>();
        Ok(cells)
    })?;
    let mut grid = Vec::new();
    for row in rows {
        let cells = row?;
        lines.push(bounded_line(&cells.join(" | ")));
        grid.push(cells);
    }
    let truncated = grid.len() > MAX_SQLITE_ROWS;
    grid.truncate(MAX_SQLITE_ROWS);
    lines.truncate(MAX_SQLITE_ROWS + 1);
    Ok((
        DocumentSection {
            title: format!("Table: {table}"),
            lines,
            table: Some(DocumentTable {
                columns,
                rows: grid,
            }),
        },
        truncated,
    ))
}

fn sqlite_error(error: rusqlite::Error) -> SqlitePreviewError {
    SqlitePreviewError::Parse(error.to_string())
}

fn render_sqlite_value(value: rusqlite::types::ValueRef<'_>) -> String {
    match value {
        rusqlite::types::ValueRef::Null => "NULL".to_string(),
        rusqlite::types::ValueRef::Integer(value) => value.to_string(),
        rusqlite::types::ValueRef::Real(value) => value.to_string(),
        rusqlite::types::ValueRef::Text(value) => String::from_utf8_lossy(value).into_owned(),
        rusqlite::types::ValueRef::Blob(value) => format!("[blob {} bytes]", value.len()),
    }
}

fn bounded_line(line: &str) -> String {
    line.trim().chars().take(MAX_LINE_CHARS).collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/sqlite_preview.rs"]
mod tests;
