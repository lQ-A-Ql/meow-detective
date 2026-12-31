//! Linux catalog and artifact checks through the public source repositories.

use domain::{EntryType, FileEntry, FileEntryId};
use persistence_source::{
    repositories::{ArtifactRepo, FileRepo},
    SourceReadAccess,
};
use persistence_sqlite::{DbError, DbResult};
use std::cmp::Ordering;

#[derive(Debug, Default)]
pub struct LinuxCatalogCounts {
    pub all: u64,
    pub visible: u64,
    pub placeholder: u64,
    pub visible_roots: u64,
    /// File and directory totals include placeholder rows, matching source type queries.
    pub file_count: u64,
    pub dir_count: u64,
    pub total_file_bytes: u64,
}

pub fn linux_catalog_counts(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<LinuxCatalogCounts> {
    let mut counts = LinuxCatalogCounts::default();
    FileRepo::new(access).visit_all(None, |entry| {
        counts.all += 1;
        if is_placeholder(&entry.path) {
            counts.placeholder += 1;
        } else {
            counts.visible += 1;
            counts.visible_roots += u64::from(entry.parent_id.is_none());
        }
        match entry.entry_type {
            EntryType::File => {
                counts.file_count += 1;
                counts.total_file_bytes = counts
                    .total_file_bytes
                    .checked_add(entry.size.unwrap_or(0))
                    .ok_or_else(|| DbError::System("catalog file byte count overflow".into()))?;
            }
            EntryType::Directory => counts.dir_count += 1,
        }
        Ok(())
    })?;
    Ok(counts)
}

pub fn count_paths_containing(
    access: &(impl SourceReadAccess + ?Sized),
    needle: &str,
) -> DbResult<u64> {
    let needle = normalize_path(needle);
    count_entries(access, |entry| {
        normalize_path(&entry.path).contains(&needle)
    })
}

pub fn count_visible_roots_named(
    access: &(impl SourceReadAccess + ?Sized),
    name: &str,
) -> DbResult<u64> {
    count_entries(access, |entry| {
        entry.parent_id.is_none() && entry.name == name && !is_placeholder(&entry.path)
    })
}

pub fn count_file_children_named(
    access: &(impl SourceReadAccess + ?Sized),
    parent_id: &str,
    name: &str,
) -> DbResult<u64> {
    let children = FileRepo::new(access).find_children(&FileEntryId(parent_id.into()))?;
    Ok(children
        .iter()
        .filter(|entry| entry.is_file() && entry.name == name)
        .count() as u64)
}

pub fn find_shortest_file_with_suffix(
    access: &(impl SourceReadAccess + ?Sized),
    suffix: &str,
) -> DbResult<Option<FileEntry>> {
    let suffix = normalize_suffix(suffix);
    select_file(access, |entry| has_suffix(&entry.path, &suffix), path_order)
}

/// Prefer qualifying `/var/` paths, then size descending and path length ascending.
pub fn find_largest_file(
    access: &(impl SourceReadAccess + ?Sized),
    min_size: u64,
) -> DbResult<Option<FileEntry>> {
    select_file(
        access,
        |entry| entry.size.unwrap_or(0) >= min_size,
        |left, right| {
            normalize_path(&right.path)
                .contains("/var/")
                .cmp(&normalize_path(&left.path).contains("/var/"))
                .then_with(|| right.size.unwrap_or(0).cmp(&left.size.unwrap_or(0)))
                .then_with(|| path_order(left, right))
        },
    )
}

fn select_file(
    access: &(impl SourceReadAccess + ?Sized),
    matches: impl Fn(&FileEntry) -> bool,
    order: impl Fn(&FileEntry, &FileEntry) -> Ordering,
) -> DbResult<Option<FileEntry>> {
    let mut best = None;
    FileRepo::new(access).visit_all(None, |entry| {
        if entry.is_file()
            && matches(&entry)
            && best
                .as_ref()
                .is_none_or(|current| order(&entry, current).is_lt())
        {
            best = Some(entry);
        }
        Ok(())
    })?;
    Ok(best)
}

pub fn artifact_count_by_type(
    access: &(impl SourceReadAccess + ?Sized),
    artifact_type: &str,
) -> DbResult<u64> {
    ArtifactRepo::new(access).count_for_family(Some(artifact_type))
}

pub fn count_linux_artifact_source_paths_with_suffix(
    access: &(impl SourceReadAccess + ?Sized),
    suffix: &str,
) -> DbResult<u64> {
    let suffix = normalize_suffix(suffix);
    let mut count = 0;
    ArtifactRepo::new(access).visit_by_family(None, |artifact| {
        if artifact.family.to_ascii_lowercase().starts_with("linux")
            && artifact
                .attrs
                .get("sourcePath")
                .and_then(|value| value.as_str())
                .is_some_and(|path| has_suffix(path, &suffix))
        {
            count += 1;
        }
        Ok(())
    })?;
    Ok(count)
}

fn count_entries(
    access: &(impl SourceReadAccess + ?Sized),
    matches: impl Fn(&FileEntry) -> bool,
) -> DbResult<u64> {
    let mut count = 0;
    FileRepo::new(access).visit_all(None, |entry| {
        count += u64::from(matches(&entry));
        Ok(())
    })?;
    Ok(count)
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

fn normalize_suffix(path: &str) -> String {
    normalize_path(path).trim_start_matches('/').to_owned()
}

fn has_suffix(path: &str, suffix: &str) -> bool {
    let path = normalize_path(path);
    path == suffix
        || path
            .strip_suffix(suffix)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

fn is_placeholder(path: &str) -> bool {
    normalize_path(path).starts_with("__partition_placeholder__/")
}

fn path_order(left: &FileEntry, right: &FileEntry) -> Ordering {
    left.path
        .chars()
        .count()
        .cmp(&right.path.chars().count())
        .then_with(|| left.path.cmp(&right.path))
        .then_with(|| left.id.0.cmp(&right.id.0))
}
