use domain::{DataSourceId, FileEntry};
use persistence_source::repositories::file_repo::MAX_FILE_QUERY_ROWS;
use persistence_source::store::{CatalogRecordStore, FileEntryRecord};
use persistence_sqlite::{DbError, DbResult};

const PAGE_SIZE: usize = 512;
const NAMES: [(&str, bool); 6] = [
    ("hostname", true),
    ("os-release", true),
    ("hosts", true),
    ("vmlinuz-", false),
    ("kubelet.conf", true),
    ("config.v2.json", true),
];

pub(super) fn collect_entries(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
) -> DbResult<Vec<FileEntry>> {
    read_entries(connection, source, MAX_FILE_QUERY_ROWS)
}

fn read_entries(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
    limit: usize,
) -> DbResult<Vec<FileEntry>> {
    if persistence_source::control::identity::source_id(connection)?.as_deref()
        != Some(source.0.as_str())
    {
        return Err(DbError::System("source catalog owner mismatch".into()));
    }
    let handle = persistence_source::runtime::require_source_store(connection)?;
    let catalog = CatalogRecordStore::from_read_handle(&handle);
    let snapshot = catalog.read_snapshot();
    let mut entries = Vec::new();
    for query in NAMES.into_iter().map(Some).chain(std::iter::once(None)) {
        let mut cursor = None;
        loop {
            persistence_sqlite::read_operation::ensure_active()?;
            let page = if let Some((name, exact)) = query {
                catalog.facts_by_name(
                    &snapshot,
                    &source.0,
                    name,
                    exact,
                    cursor.as_deref(),
                    PAGE_SIZE,
                )
            } else {
                catalog.facts_by_path_prefix(
                    &snapshot,
                    &source.0,
                    "etc/kubernetes/manifests/",
                    cursor.as_deref(),
                    PAGE_SIZE,
                )
            }
            .map_err(|error| DbError::System(error.to_string()))?;
            for record in page.records {
                if relevant(&record) {
                    if entries.len() == limit {
                        return Err(DbError::System(
                            "Linux facts exceed catalog query limit".into(),
                        ));
                    }
                    entries.push(persistence_source::repositories::file_repo::file_entry(
                        record,
                    ));
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    entries.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.id.0.cmp(&right.id.0))
    });
    entries.dedup_by(|left, right| left.id == right.id);
    Ok(entries)
}

fn relevant(record: &FileEntryRecord) -> bool {
    if record.deleted {
        return false;
    }
    let path = super::normalized(&record.path);
    if path.contains("/overlay2/") {
        return false;
    }
    [
        "etc/hostname",
        "etc/hosts",
        "os-release",
        "etc/kubernetes/kubelet.conf",
    ]
    .iter()
    .any(|suffix| super::path_matches(&path, suffix))
        || record.name.starts_with("vmlinuz-")
        || path.contains("etc/kubernetes/manifests/")
        || path.contains("var/lib/docker/containers/") && record.name == "config.v2.json"
}

#[cfg(test)]
#[path = "../../tests/unit/linux_evidence_facts/catalog.rs"]
mod tests;
