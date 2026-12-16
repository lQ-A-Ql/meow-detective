//! Native catalog assertions used by E01 integration regressions.

use crate::{repositories::file_repo::FileRepo, SourceReadAccess, SourceWriteAccess};
use domain::{DataSourceId, EntryType, FileEntryId};
use persistence_sqlite::{DbError, DbResult};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct CatalogCounts {
    pub rows: u64,
    pub files: u64,
    pub directories: u64,
    pub roots: u64,
    pub root_children: u64,
    pub reachable: u64,
    pub orphans: u64,
    pub foreign_rows: u64,
    pub invalid_types: u64,
    pub empty_non_root_paths: u64,
    pub files_without_size: u64,
}

pub fn catalog_counts(
    session: &impl SourceReadAccess,
    source: &DataSourceId,
) -> DbResult<CatalogCounts> {
    let mut counts = CatalogCounts::default();
    let mut parents = BTreeMap::new();
    FileRepo::new(session).visit_all(None, |entry| {
        if entry.data_source_id != *source {
            counts.foreign_rows += 1;
            return Ok(());
        }
        counts.rows += 1;
        match entry.entry_type {
            EntryType::File => {
                counts.files += 1;
                counts.files_without_size += u64::from(entry.size.is_none());
            }
            EntryType::Directory => counts.directories += 1,
        }
        counts.roots += u64::from(entry.parent_id.is_none());
        counts.empty_non_root_paths +=
            u64::from(entry.parent_id.is_some() && entry.path.trim().is_empty());
        parents.insert(entry.id.0, entry.parent_id.map(|id| id.0));
        Ok(())
    })?;
    let roots: BTreeSet<_> = parents
        .iter()
        .filter_map(|(id, parent)| parent.is_none().then_some(id.clone()))
        .collect();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, parent) in &parents {
        if let Some(parent) = parent {
            counts.root_children += u64::from(roots.contains(parent));
            counts.orphans += u64::from(!parents.contains_key(parent));
            children
                .entry(parent.as_str())
                .or_default()
                .push(id.as_str());
        }
    }
    let mut pending: Vec<_> = roots.iter().map(String::as_str).collect();
    let mut reachable = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if reachable.insert(id) {
            if let Some(next) = children.get(id) {
                pending.extend(next.iter().copied());
            }
        }
    }
    counts.reachable = reachable.len() as u64;
    Ok(counts)
}

pub fn bounded_extraction_candidates(
    session: &impl SourceReadAccess,
    source: &DataSourceId,
) -> DbResult<Vec<(String, u64)>> {
    let mut candidates = Vec::new();
    FileRepo::new(session).visit_all(Some(&source.0), |entry| {
        if entry.entry_type == EntryType::File && !entry.encrypted {
            if let Some(size @ 1..=4_194_304) = entry.size {
                candidates.push((entry.id.0, size));
                candidates.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
                if candidates.len() > 512 {
                    candidates.pop();
                }
            }
        }
        Ok(())
    })?;
    Ok(candidates)
}

pub fn root_child_name_count(
    session: &impl SourceReadAccess,
    source: &DataSourceId,
    name: &str,
) -> DbResult<i64> {
    let repo = FileRepo::new(session);
    let roots = repo
        .find_roots(source)?
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    let mut count = 0;
    repo.visit_all(Some(&source.0), |entry| {
        if entry
            .parent_id
            .as_ref()
            .is_some_and(|parent| roots.contains(parent))
            && entry.name.eq_ignore_ascii_case(name)
        {
            count += 1;
        }
        Ok(())
    })?;
    Ok(count)
}

pub fn child_name_count(
    session: &impl SourceReadAccess,
    parent: &str,
    name: &str,
) -> DbResult<i64> {
    let children = FileRepo::new(session).find_children(&FileEntryId(parent.into()))?;
    Ok(children
        .into_iter()
        .filter(|entry| entry.name == name)
        .count() as i64)
}

pub fn emulation_bypass_candidates(
    session: &impl SourceReadAccess,
    source: &DataSourceId,
) -> DbResult<Vec<(String, i64)>> {
    let mut candidates = Vec::new();
    FileRepo::new(session).visit_all(Some(&source.0), |entry| {
        let path = entry.path.to_ascii_lowercase();
        if candidates.len() < 20 && (path.contains("utilman") || path.contains("cmd.exe")) {
            candidates.push((entry.path, i64::from(entry.deleted)));
        }
        Ok(())
    })?;
    Ok(candidates)
}

/// Apply to an unsealed test generation prepared by the shared catalog helper.
pub fn retain_catalog_partition(
    session: &impl SourceWriteAccess,
    source: &DataSourceId,
    partition: u32,
) -> DbResult<()> {
    let store = crate::runtime::require_source_store_for_write(session)?;
    let records = crate::store::CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = records.read_snapshot();
    let mut cursor = None;
    loop {
        let page = records
            .list_all(
                &snapshot,
                &source.0,
                cursor.as_deref(),
                crate::store::ScanDirection::Forward,
                512,
            )
            .map_err(|error| DbError::System(error.to_string()))?;
        for record in page.records {
            if record
                .partition_index
                .is_some_and(|index| index != partition)
            {
                records
                    .delete(&source.0, &record.id, crate::store::PersistMode::SyncAll)
                    .map_err(|error| DbError::System(error.to_string()))?;
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}
