//! Source-owned SQLite row conversion and bounded SQL construction helpers.
pub(crate) use persistence_sqlite::parse_datetime;

pub(crate) fn placeholders(start: usize, count: usize) -> String {
    (start..start + count)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}
