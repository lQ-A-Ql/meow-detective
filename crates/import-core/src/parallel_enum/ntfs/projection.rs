use super::arena::{Arena, Fact};
use crate::parallel_enum::ParallelEnumError as Error;
use evidence_access::file_service::{extension, visibility};
use persistence_source::store::{CatalogEntryType, FileEntryRecord};
use rayon::prelude::*;
use source_kernel::resources::{current_pool, ResourceError, Resources};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

const MAX_PATH: usize = 256 * 1024;
const MAX_CACHE: usize = 256 * 1024 * 1024;
const OUTPUT_BYTES: usize = 2 * 1024 * 1024;
type AdmittedRows = (Vec<FileEntryRecord>, Box<dyn Send + Sync>);

pub(super) struct Projection {
    pub(super) arena: Arena,
    paths: HashMap<u64, String>,
    order: Vec<usize>,
    next: usize,
}

impl Projection {
    pub(super) fn prepare(
        mut arena: Arena,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> Result<Self, Error> {
        let mut order: Vec<_> = (0..arena.facts.len()).collect();
        order.sort_unstable_by_key(|&i| arena.facts[i].record.record_number);
        for &i in &order {
            Error::check_active(cancel, deadline)?;
            let fact = &arena.facts[i];
            if fact.record.record_number == 5 {
                continue;
            }
            let parent = fact
                .representative
                .as_ref()
                .map_or(fact.record.parent_ref, |r| r.0);
            let valid = arena.get(parent).is_some_and(|dir| {
                dir.representative
                    .as_ref()
                    .map_or(dir.record.is_dir, |r| r.2)
                    && (fact.representative.is_some()
                        || dir.accepts(fact.record.parent_sequence_number))
            });
            arena.facts[i].parent = valid.then_some(parent);
        }
        Ok(Self {
            arena,
            paths: HashMap::from([(5, String::new())]),
            order,
            next: 0,
        })
    }

    pub(super) fn validate(
        &mut self,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> Result<(), Error> {
        let mut bytes = 0;
        let mut chain = Vec::new();
        let mut visiting = vec![false; self.order.len()];
        for &index in &self.order {
            Error::check_active(cancel, deadline)?;
            let leaf = &self.arena.facts[index];
            let Some(mut id) = leaf.parent else {
                if leaf.record.record_number != 5 && path_len(leaf, None) > MAX_PATH {
                    return Err(Error::MftResourceLimit("resolved path bytes"));
                }
                continue;
            };
            while !self.paths.contains_key(&id) {
                Error::check_active(cancel, deadline)?;
                let i = self.arena.index[&id];
                if std::mem::replace(&mut visiting[i], true) {
                    return Err(Error::MftParams("directory cycle in MFT".into()));
                }
                if chain.len() >= 65_535 {
                    return Err(Error::MftResourceLimit("path ancestor chain"));
                }
                chain.push(i);
                let Some(parent) = self.arena.facts[i].parent else {
                    break;
                };
                id = parent;
            }
            while let Some(i) = chain.pop() {
                Error::check_active(cancel, deadline)?;
                visiting[i] = false;
                let fact = &self.arena.facts[i];
                let parent = fact.parent.map(|p| self.paths[&p].as_str());
                let length = path_len(fact, parent);
                bytes += length;
                if length > MAX_PATH || bytes > MAX_CACHE {
                    return Err(Error::MftResourceLimit("resolved parent path bytes"));
                }
                self.arena.budget.reserve(length + 80)?;
                self.paths
                    .insert(fact.record.record_number, path(fact, parent));
            }
            if path_len(leaf, leaf.parent.map(|p| self.paths[&p].as_str())) > MAX_PATH {
                return Err(Error::MftResourceLimit("resolved path bytes"));
            }
        }
        self.order
            .retain(|&i| self.arena.facts[i].record.record_number != 5);
        Ok(())
    }

    pub(super) fn next_batch(
        &mut self,
        source: &str,
        partition: u32,
        root: &str,
        cancel: &AtomicBool,
        deadline: Option<u64>,
        max_rows: usize,
    ) -> persistence_sqlite::DbResult<Option<AdmittedRows>> {
        if self.next == self.order.len() {
            return Ok(None);
        }
        let start = self.next;
        let mut bytes = 0usize;
        for &i in self.order[start..].iter().take(max_rows) {
            evidence_core::reader::check_read_control(cancel, deadline)?;
            let fact = &self.arena.facts[i];
            let path = path_len(fact, fact.parent.map(|p| self.paths[&p].as_str()));
            let row = size_of::<FileEntryRecord>()
                + path
                + source.len()
                + root.len()
                + fact.name().len()
                + fact.record.name.len()
                + 96;
            if bytes != 0 && bytes + row > OUTPUT_BYTES {
                break;
            }
            bytes += row;
            self.next += 1;
        }
        let pool = current_pool();
        let hold = pool
            .try_acquire(
                Resources {
                    bytes: (bytes * 2 + 2048) as u64,
                    ..Default::default()
                },
                None,
            )
            .map_err(ResourceError::into_io)?;
        let indices = &self.order[start..self.next];
        // Other partitions may be scanning the MFT while this partition is already
        // being written. A transient lack of CPU slots cannot abort an open writer.
        let _first = pool
            .acquire_blocking(
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
                cancel,
            )
            .map_err(ResourceError::into_io)?;
        let mut extra = Vec::new();
        for _ in 1..indices.len().div_ceil(512) {
            match pool.try_acquire(
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
                None,
            ) {
                Ok(slot) => extra.push(slot),
                Err(ResourceError::Busy) => break,
                Err(error) => return Err(ResourceError::into_io(error).into()),
            }
        }
        let lanes = extra.len() + 1;
        let facts = &self.arena.facts;
        let paths = &self.paths;
        let render = |&i: &usize| {
            let fact = &facts[i];
            let resolved = path(fact, fact.parent.map(|p| paths[&p].as_str()));
            project(fact, source, partition, root, resolved)
        };
        let records = if lanes > 1 {
            indices
                .par_iter()
                .with_min_len(indices.len().div_ceil(lanes))
                .map(render)
                .collect()
        } else {
            indices.iter().map(render).collect()
        };
        Ok(Some((records, Box::new(hold))))
    }
}

fn path_len(fact: &Fact, parent: Option<&str>) -> usize {
    let prefix = match parent {
        Some(p) => p.len() + usize::from(!p.is_empty()),
        None => {
            let group = if fact.record.deleted {
                "/$DeletedOrphans/"
            } else {
                "/$Unresolved/"
            };
            group.len() + fact.record.record_number.max(1).ilog10() as usize + 2
        }
    };
    prefix + fact.name().len()
}

fn path(fact: &Fact, parent: Option<&str>) -> String {
    let name = fact.name();
    match parent {
        Some("") => name.to_owned(),
        Some(prefix) => format!("{prefix}/{name}"),
        None => {
            let group = if fact.record.deleted {
                "$DeletedOrphans"
            } else {
                "$Unresolved"
            };
            format!("/{group}/{}-{name}", fact.record.record_number)
        }
    }
}

fn project(fact: &Fact, source: &str, partition: u32, root: &str, path: String) -> FileEntryRecord {
    let r = &fact.record;
    let (hidden, system) = visibility(&r.name, &r.name, r.hidden, r.system);
    FileEntryRecord {
        id: format!("mft:{partition}:{}", r.record_number),
        parent_id: Some(match fact.parent {
            Some(parent) if parent != 5 => format!("mft:{partition}:{parent}"),
            _ => root.into(),
        }),
        data_source_id: source.into(),
        path,
        name: fact.name().into(),
        entry_type: if r.is_dir {
            CatalogEntryType::Directory
        } else {
            CatalogEntryType::File
        },
        size: (!r.is_dir && !fact.unknown_size).then_some(r.size),
        ext: (!r.is_dir).then(|| extension(&r.name)).flatten(),
        deleted: r.deleted,
        hidden,
        system,
        read_only: r.read_only,
        archive: r.archive,
        encrypted: Some(r.encrypted),
        created: r.created_at,
        modified: r.modified_at,
        accessed: r.accessed_at,
        changed: r.changed_at,
        hash_sha256: None,
        unix_mode: None,
        partition_index: Some(partition),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parallel_enum/path_projection.rs"]
mod tests;
