//! Read-only SQLite document previews from evidence bytes.

mod preview;

pub use preview::{preview_sqlite_document, SqlitePreviewError};
