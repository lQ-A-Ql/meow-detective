use super::super::{
    AssertionHeadChange, AssertionVersionRecord, EvidenceLineageRepo, LineageRepoError,
    LineageRepoResult,
};
use super::{ArchiveRead, Index, NativeRecord, Registration};
use domain::evidence_lineage::{EvidenceRef, ExecutionEvidenceLink};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    #[cfg(feature = "test-fixtures")]
    pub fn investigation_contains(&self, subject: &EvidenceRef) -> LineageRepoResult<bool> {
        use domain::evidence_lineage::EvidenceKind;
        let kind = match subject.kind() {
            EvidenceKind::Artifact => "artifact",
            EvidenceKind::Timeline => "timeline_event",
            _ => return Err(LineageRepoError::Binding("analysis subject")),
        };
        let source = subject
            .source()
            .ok_or(LineageRepoError::Binding("analysis source"))?;
        let id = subject
            .local_id()
            .ok_or(LineageRepoError::Binding("analysis identity"))?;
        let environment = format!("source:{}@{}", source.source_id, source.revision);
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM analysis_object_links
            WHERE environment_object_id=?1 AND evidence_source_id=?2 AND analysis_object_id=?3
            AND analysis_kind=?4 AND relation_kind='observed_on')",
            rusqlite::params![environment, source.source_id, id, kind],
            |row| row.get(0),
        )?;
        if exists {
            return Ok(true);
        }
        for reg in self
            .cached_archives_in_scope(
                &source.case_id,
                Some((&source.source_id, source.revision)),
                i64::MAX as u64,
            )?
            .iter()
        {
            if reg.seal.kind != "native-processing" {
                continue;
            }
            let ready:bool=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM lineage_investigation_archives a
                JOIN lineage_projection_intents i ON i.case_id=a.case_id AND i.intent_id=a.intent_id
                WHERE a.case_id=?1 AND a.canonical_intent=?2 AND a.environment_id=?3 AND i.state='completed')",
                rusqlite::params![source.case_id,reg.intent,environment],|row|row.get(0))?;
            if ready
                && self
                    .archive_scan(reg, Index::AnalysisObject, id, 0, 2)?
                    .iter()
                    .any(|r| r.record.version.definition().subject == *subject)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn has_processing_archive(&self, case: &str, intent: &str) -> LineageRepoResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM lineage_archives
            WHERE case_id=?1 AND intent_id=?2 AND kind='native-processing')",
            rusqlite::params![case, intent],
            |row| row.get(0),
        )?)
    }

    pub(in super::super) fn reader(&self) -> LineageRepoResult<&dyn ArchiveRead> {
        if let Some(reader) = self.archive.get() {
            return Ok(reader.as_ref());
        }
        self.archive
            .set(super::open_reader(self.conn)?)
            .map_err(|_| LineageRepoError::Conflict("archive reader"))?;
        Ok(self
            .archive
            .get()
            .expect("initialized archive reader")
            .as_ref())
    }

    pub fn verify_archives(&self, case: &str) -> LineageRepoResult<u64> {
        let expected: u64 = self.conn.query_row(
            "SELECT count(*) FROM forensic_ledger WHERE case_id=?1 AND action='lineage.archive.publish'",
            [case], |row| row.get(0))?;
        let mut count = 0u64;
        let mut cursor = 0u64;
        let mut total = 0u64;
        while total < expected {
            let page = self.archive_registration_page(case, cursor, 100)?;
            if page.is_empty() {
                return Err(LineageRepoError::Conflict("missing archive registration"));
            }
            total += page.len() as u64;
            for registration in page {
                self.reader()?.verify(&registration)?;
                count = count
                    .checked_add(registration.seal.count)
                    .ok_or(LineageRepoError::Limit("archive fact count"))?;
                cursor = registration.sequence;
            }
        }
        let actual: u64 = self.conn.query_row(
            "SELECT coalesce(max(sequence),0) FROM forensic_ledger
            WHERE case_id=?1 AND action='lineage.archive.publish'",
            [case],
            |row| row.get(0),
        )?;
        if expected != total || actual != cursor {
            return Err(LineageRepoError::Conflict("archive registration cursor"));
        }
        Ok(count)
    }

    pub(crate) fn archive_lookup(
        &self,
        registrations: &[Registration],
        index: Index,
        id: &str,
    ) -> LineageRepoResult<Option<(u64, NativeRecord)>> {
        self.lookup_archives(registrations.iter().rev(), index, id)
    }

    fn lookup_archives<'a>(
        &self,
        registrations: impl Iterator<Item = &'a Registration>,
        index: Index,
        id: &str,
    ) -> LineageRepoResult<Option<(u64, NativeRecord)>> {
        for entry in registrations {
            let hit = match index {
                Index::Head => self.archive_latest_head(entry, id, false)?,
                _ => self.archive_scan(entry, index, id, 0, 1)?.pop(),
            };
            if let Some(hit) = hit {
                return Ok(Some((entry.sequence, hit.record)));
            }
        }
        Ok(None)
    }

    pub(in super::super) fn archive_version(
        &self,
        case: &str,
        id: &str,
    ) -> LineageRepoResult<Option<AssertionVersionRecord>> {
        let record = |sequence, r: super::NativeRecord| {
            if r.version.identity().version_id() != id || r.version.identity().case_id() != case {
                return Err(LineageRepoError::Conflict("archive version identity"));
            }
            Ok(AssertionVersionRecord {
                version: r.version,
                relation: r.relation,
                ledger_sequence: sequence,
            })
        };
        if let Some((_, lookup)) = self
            .archive_lookup
            .borrow()
            .as_ref()
            .filter(|(scope, _)| scope == case)
        {
            return lookup
                .lookup_version(id)?
                .map(|(sequence, value)| record(sequence, value))
                .transpose();
        }
        let registrations = self.cached_archives(case, i64::MAX as u64)?;
        for registration in registrations.iter() {
            if let Some(hit) = self
                .archive_scan(registration, Index::Version, id, 0, 1)?
                .pop()
            {
                return record(registration.sequence, hit.record).map(Some);
            }
        }
        Ok(None)
    }

    pub(in super::super) fn archive_head(
        &self,
        case: &str,
        key: &str,
    ) -> LineageRepoResult<Option<AssertionHeadChange>> {
        let registrations = self.cached_archives(case, i64::MAX as u64)?;
        for registration in registrations.iter().rev() {
            if let Some(hit) = self.archive_latest_head(registration, key, true)? {
                let r = hit.record;
                let identity = r.version.identity();
                if identity.logical_key() != key || identity.case_id() != case {
                    return Err(LineageRepoError::Conflict("archive head identity"));
                }
                return Ok(Some(AssertionHeadChange {
                    identity: identity.clone(),
                    previous: r.previous,
                    ledger_sequence: registration.sequence,
                }));
            }
        }
        Ok(None)
    }

    pub(in super::super) fn archive_reference(
        &self,
        case: &str,
        id: &str,
        source: Option<&domain::structure::SourceRevisionRef>,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        let scope = source.map(|s| (s.source_id.as_str(), s.revision));
        let registrations = self.cached_archives_in_scope(case, scope, i64::MAX as u64)?;
        self.archive_reference_in(case, id, source, &registrations)
    }

    pub(super) fn archive_reference_in(
        &self,
        case: &str,
        id: &str,
        source: Option<&domain::structure::SourceRevisionRef>,
        registrations: &[Registration],
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        let registrations = registrations.iter().rev().filter(|entry| {
            source.is_none_or(|source| {
                entry.seal.source_id == source.source_id && entry.seal.revision == source.revision
            })
        });
        let Some((_, record)) = self.lookup_archives(registrations, Index::Reference, id)? else {
            return Ok(None);
        };
        for reference in record.references() {
            if reference.case_id() == case && reference.canonical_id()? == id {
                return Ok(Some(reference.clone()));
            }
        }
        Err(LineageRepoError::Conflict("archive reference identity"))
    }

    pub(in super::super) fn archive_execution(
        &self,
        case: &str,
        id: &str,
    ) -> LineageRepoResult<Option<ExecutionEvidenceLink>> {
        let registrations = self.cached_archives(case, i64::MAX as u64)?;
        let Some((_, record)) = self.archive_lookup(&registrations, Index::Execution, id)? else {
            return Ok(None);
        };
        if record.execution.id() != id || record.execution.subject().case_id() != case {
            return Err(LineageRepoError::Conflict("archive execution identity"));
        }
        Ok(Some(record.execution))
    }

    pub(in super::super) fn archived_outputs(
        &self,
        reference: &EvidenceRef,
        outputs: &mut Vec<EvidenceRef>,
    ) -> LineageRepoResult<()> {
        let mut count = outputs.len();
        self.visit_archived_outputs(reference, |_, record| {
            outputs.push(record.execution.subject().clone());
            count += 1;
            if count > 4096 {
                return Err(LineageRepoError::Limit("availability references"));
            }
            Ok(())
        })
    }

    pub(in super::super) fn archived_outputs_with_records(
        &self,
        reference: &EvidenceRef,
        outputs: &mut Vec<(EvidenceRef, Option<super::super::AssertionVersionRecord>)>,
    ) -> LineageRepoResult<()> {
        let mut count = outputs.len();
        self.visit_archived_outputs(reference, |sequence, record| {
            let subject = record.execution.subject().clone();
            outputs.push((
                subject,
                Some(super::super::AssertionVersionRecord {
                    version: record.version,
                    relation: record.relation,
                    ledger_sequence: sequence,
                }),
            ));
            count += 1;
            if count > 4096 {
                return Err(LineageRepoError::Limit("availability references"));
            }
            Ok(())
        })
    }

    fn visit_archived_outputs(
        &self,
        reference: &EvidenceRef,
        mut push: impl FnMut(u64, NativeRecord) -> LineageRepoResult<()>,
    ) -> LineageRepoResult<()> {
        let Some(source) = reference.source() else {
            return Ok(());
        };
        let id = reference.canonical_id()?;
        for registration in self
            .cached_archives_in_scope(
                reference.case_id(),
                Some((&source.source_id, source.revision)),
                i64::MAX as u64,
            )?
            .iter()
        {
            if registration.seal.kind != "native-processing" {
                continue;
            }
            let mut after = 0;
            loop {
                let records = self.archive_scan(registration, Index::BySubject, &id, after, 16)?;
                let done = records.len() < 16;
                for hit in records {
                    after = hit.ordinal;
                    if hit.record.relation.requires_input() && hit.record.first_publication {
                        push(registration.sequence, hit.record)?;
                    }
                }
                if done {
                    break;
                }
            }
        }
        Ok(())
    }
}
