use super::super::{LineageRepoError, LineageRepoResult};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) const PARENT_MEMO_ENTRIES: usize = 4096;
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
        let id = reference.canonical_id_str();
        if let Some((saved, answer)) = self.entries.get(id) {
            if saved == reference {
                return Ok(*answer);
            }
            // Keep the same exact lookup and comparison for an ID/body conflict.
            return read(id);
        }
        let answer = read(id)?;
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
            self.order.push_back(id.to_owned());
            self.entries
                .insert(id.to_owned(), (reference.clone(), answer));
        }
        Ok(answer)
    }
}

#[derive(Clone, Copy)]
pub(super) enum FileParent {
    Published,
    Catalog,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_archive_fixed_inputs<'r, M: crate::CaseWriteMode>(
    repo: &super::super::EvidenceLineageRepo<'_, M>,
    authority: &mut super::super::ProjectionExecutionAuthority<'_, '_>,
    record: &super::ArchiveRegistrationInput<'r>,
    generation: &domain::evidence_lineage::GenerationRef,
    catalog_contains: &impl Fn(&str) -> LineageRepoResult<bool>,
    parents: &mut RegistrationLookup<FileParent>,
    current: &RegistrationBatch,
) -> LineageRepoResult<Vec<&'r EvidenceRef>> {
    let mut proved_files = Vec::new();
    for (parent, historical) in record.fixed_inputs.iter().zip(record.historical_parents) {
        if parent.kind() != EvidenceKind::File || parent.generation() != Some(generation) {
            authority.validation.require_available(repo, parent)?;
            authority.validation.require_receipt_inputs(repo, parent)?;
            continue;
        }
        let route = parents.get(parent, |id| {
            // The historical answer is bound to the checked archive list.
            // SQLite bodies may have appeared since preparation.
            if let Some(body) = current.references.get(id) {
                if body != parent {
                    return Err(LineageRepoError::Conflict("reference body"));
                }
                return Ok(FileParent::Published);
            }
            if *historical {
                return Ok(FileParent::Published);
            }
            let file_id = parent
                .local_id()
                .ok_or(LineageRepoError::Binding("archive parent file identity"))?;
            if !catalog_contains(file_id)? {
                return Err(LineageRepoError::Binding("archive parent file membership"));
            }
            Ok(FileParent::Catalog)
        })?;
        match route {
            FileParent::Published => {
                let has_sql = current.outputs.contains(parent.canonical_id_str());
                authority
                    .validation
                    .require_available_with_bound_root(repo, parent, has_sql)?;
                if !has_sql {
                    proved_files.push(parent);
                }
            }
            FileParent::Catalog => authority.validation.require_generation(repo, generation)?,
        }
        authority.validation.require_receipt_inputs(repo, parent)?;
    }
    Ok(proved_files)
}

pub(super) fn archive_output_candidates<'a>(
    case: &str,
    generation: &domain::evidence_lineage::GenerationRef,
    batch: &[super::ArchiveRegistrationInput<'a>],
) -> LineageRepoResult<Vec<&'a str>> {
    let mut ids = HashSet::new();
    for record in batch {
        if matches!(
            record.subject.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) {
            if record.subject.case_id() != case || record.subject.generation() != Some(generation) {
                return Err(LineageRepoError::Binding("archive subject scope"));
            }
            ids.insert(record.subject.canonical_id_str());
        }
        for parent in record.fixed_inputs {
            if parent.kind() == EvidenceKind::File && parent.generation() == Some(generation) {
                if parent.case_id() != case {
                    return Err(LineageRepoError::Binding("archive parent scope"));
                }
                ids.insert(parent.canonical_id_str());
            }
        }
    }
    Ok(ids.into_iter().collect())
}

pub(super) fn require_object_publications(
    conn: &rusqlite::Connection,
    generation: &domain::evidence_lineage::GenerationRef,
    batch: &[super::ArchiveRegistrationInput<'_>],
) -> LineageRepoResult<()> {
    let mut versions = HashSet::new();
    for input in batch.iter().flat_map(|record| record.fixed_inputs) {
        let Some(id) = input.object_version_id() else {
            continue;
        };
        if !versions.insert(id.0.as_str()) {
            continue;
        }
        let published = conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM storage_version_publications
                 WHERE version_id=?1 AND source_id=?2)",
            )?
            .query_row([&id.0, &generation.source_revision().source_id], |row| {
                row.get::<_, bool>(0)
            })?;
        if !published || input.case_id() != generation.case_id() {
            return Err(LineageRepoError::Binding("archive object version"));
        }
    }
    Ok(())
}

pub(super) fn preload_archive_subjects<M: crate::CaseWriteMode>(
    repo: &super::super::EvidenceLineageRepo<'_, M>,
    case: &str,
    source: &domain::structure::SourceRevisionRef,
    filter: &super::reference_filter::RegistrationReferenceFilter,
    current: &RegistrationBatch,
    batch: &[super::ArchiveRegistrationInput<'_>],
) -> LineageRepoResult<HashMap<String, super::ArchivedSubjectInspect>> {
    let lookup = repo
        .archive_lookup
        .borrow()
        .as_ref()
        .filter(|(scope, _)| scope == case)
        .map(|(_, lookup)| std::rc::Rc::clone(lookup));
    let lookup = lookup.ok_or(LineageRepoError::Binding("archive lookup preparation"))?;
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for record in batch {
        let subject = record.subject;
        if !matches!(
            subject.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) || subject.source() != Some(source)
        {
            continue;
        }
        let id = subject.canonical_id_str();
        if !filter.excludes(subject, id) && !current.references.contains_key(id) && seen.insert(id)
        {
            candidates.push(id.to_owned());
        }
    }
    if candidates.is_empty() {
        return Ok(HashMap::new());
    }
    let answers = lookup.inspect_subjects(case, source, &candidates)?;
    if candidates.iter().any(|id| !answers.contains_key(id)) {
        return Err(LineageRepoError::Conflict(
            "incomplete archive subject lookup",
        ));
    }
    Ok(answers)
}

#[derive(Default)]
pub(super) struct RegistrationBatch {
    pub(super) references: HashMap<String, EvidenceRef>,
    pub(super) outputs: HashSet<String>,
}

/// Fetch mutable references and required links together, after publishing the summary.
pub(super) fn registration_batch(
    conn: &rusqlite::Connection,
    case: &str,
    ids: &[&str],
) -> LineageRepoResult<RegistrationBatch> {
    use std::sync::OnceLock;
    static SQL: OnceLock<String> = OnceLock::new();
    let mut present = RegistrationBatch::default();
    if ids.is_empty() {
        return Ok(present);
    }
    let mut statement = conn.prepare_cached(SQL.get_or_init(|| {
        format!(
            "WITH targets(id) AS (VALUES {})
             SELECT id, r.reference_json, EXISTS (
                 SELECT 1 FROM evidence_support_links
                 INDEXED BY idx_evidence_support_links_required_subject
                 WHERE case_id = ?1 AND required = 1 AND subject_ref_id = targets.id
             ) AS required_output
             FROM targets LEFT JOIN lineage_evidence_refs r
               ON r.case_id=?1 AND r.ref_id=targets.id
             WHERE targets.id IS NOT NULL AND (r.ref_id IS NOT NULL OR required_output)",
            (2..=OUTPUT_QUERY_SUBJECTS + 1)
                .map(|parameter| format!("(?{parameter})"))
                .collect::<Vec<_>>()
                .join(","),
        )
    }))?;
    for chunk in ids.chunks(OUTPUT_QUERY_SUBJECTS) {
        let ids = chunk.iter().map(|id| Some(*id)).chain(std::iter::repeat_n(
            None,
            OUTPUT_QUERY_SUBJECTS - chunk.len(),
        ));
        let mut rows = statement.query(rusqlite::params_from_iter(
            std::iter::once(Some(case)).chain(ids),
        ))?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if let Some(json) = row.get::<_, Option<String>>(1)? {
                let body: EvidenceRef = super::super::storage::decode(&json)?;
                if body.case_id() != case || body.canonical_id_str() != id {
                    return Err(LineageRepoError::Conflict("reference identity"));
                }
                present.references.insert(id.clone(), body);
            }
            if row.get::<_, bool>(2)? {
                present.outputs.insert(id);
            }
        }
    }
    Ok(present)
}
