use super::super::{LineageRepoError, LineageRepoResult};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) const PARENT_MEMO_ENTRIES: usize = 4096;
pub(super) const SUBJECT_MEMO_ENTRIES: usize = 256;
const MAX_MEMO_TEXT_BYTES: usize = 512;
pub(super) const OUTPUT_QUERY_SUBJECTS: usize = 256;

pub(super) struct RegistrationLookup<T> {
    pub(super) entries: HashMap<String, (EvidenceRef, T)>,
    order: VecDeque<String>,
    limit: usize,
}

impl<T: Copy> RegistrationLookup<T> {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            limit,
        }
    }

    pub(super) fn get(
        &mut self,
        reference: &EvidenceRef,
        read: impl FnOnce(&str) -> LineageRepoResult<T>,
    ) -> LineageRepoResult<T> {
        let id = reference.canonical_id()?;
        if let Some((saved, answer)) = self.entries.get(&id) {
            if saved == reference {
                return Ok(*answer);
            }
            // Keep the same exact lookup and comparison for an ID/body conflict.
            return read(&id);
        }
        let answer = read(&id)?;
        if self.limit > 0
            && reference
                .generation()
                .zip(reference.local_id())
                .is_some_and(|(generation, local)| {
                    let source = generation.source_revision();
                    id.len() * 3
                        + source.case_id.len()
                        + source.source_id.len()
                        + generation.generation().len()
                        + local.len()
                        <= MAX_MEMO_TEXT_BYTES
                })
        {
            if self.entries.len() == self.limit {
                let oldest = self.order.pop_front().expect("nonempty registration memo");
                self.entries.remove(&oldest);
            }
            self.order.push_back(id.clone());
            self.entries.insert(id, (reference.clone(), answer));
        }
        Ok(answer)
    }
}

#[derive(Clone, Copy)]
pub(super) enum FileParent {
    Published,
    Catalog,
}

pub(super) fn file_output_candidates(
    case: &str,
    generation: &domain::evidence_lineage::GenerationRef,
    batch: &[super::ArchiveRegistrationInput<'_>],
) -> LineageRepoResult<Vec<String>> {
    let mut ids = HashSet::new();
    for record in batch {
        for parent in record.fixed_inputs {
            if parent.kind() == EvidenceKind::File && parent.generation() == Some(generation) {
                if parent.case_id() != case {
                    return Err(LineageRepoError::Binding("archive parent scope"));
                }
                ids.insert(parent.canonical_id()?);
            }
        }
    }
    Ok(ids.into_iter().collect())
}

/// A missing required link proves there are no SQLite outputs for this File.
/// A hit still uses the normal assertion query and graph validation. Files
/// never have archive-backed outputs in the availability graph.
pub(super) fn required_output_subjects(
    conn: &rusqlite::Connection,
    case: &str,
    ids: &[String],
) -> LineageRepoResult<HashSet<String>> {
    use std::sync::OnceLock;
    static SQL: OnceLock<String> = OnceLock::new();
    let mut present = HashSet::new();
    if ids.is_empty() {
        return Ok(present);
    }
    let mut statement = conn.prepare_cached(SQL.get_or_init(|| {
        format!(
            "WITH targets(id) AS (VALUES {})
             SELECT id FROM targets WHERE EXISTS (
                 SELECT 1 FROM evidence_support_links
                 INDEXED BY idx_evidence_support_links_required_subject
                 WHERE case_id = ?1 AND required = 1 AND subject_ref_id = targets.id
             )",
            (2..=OUTPUT_QUERY_SUBJECTS + 1)
                .map(|parameter| format!("(?{parameter})"))
                .collect::<Vec<_>>()
                .join(","),
        )
    }))?;
    for chunk in ids.chunks(OUTPUT_QUERY_SUBJECTS) {
        let ids = chunk
            .iter()
            .map(|id| Some(id.as_str()))
            .chain(std::iter::repeat_n(
                None,
                OUTPUT_QUERY_SUBJECTS - chunk.len(),
            ));
        for row in statement.query_map(
            rusqlite::params_from_iter(std::iter::once(Some(case)).chain(ids)),
            |row| row.get(0),
        )? {
            present.insert(row?);
        }
    }
    Ok(present)
}
