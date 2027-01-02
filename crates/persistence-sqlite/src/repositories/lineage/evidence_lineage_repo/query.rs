use std::borrow::Cow;

use domain::evidence_lineage::{
    AssertionIdentity, AssertionSemanticVersion, EvidenceRef, LineageSnapshot, SupportGroup,
};
use domain::structure::canonical_blake3;
use rusqlite::{params, OptionalExtension};

use super::{
    archive::{Index, Lookup},
    storage, AssertionHeadChange, AssertionVersionRecord, EvidenceLineageRepo, LineagePage,
    LineagePageRequest, LineageRepoError, LineageRepoResult,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn assertion_version<'version>(
        &self,
        identity: &AssertionIdentity,
        published: Option<&'version AssertionSemanticVersion>,
    ) -> LineageRepoResult<Cow<'version, AssertionSemanticVersion>> {
        if let Some(version) = published.filter(|version| version.identity() == identity) {
            return Ok(Cow::Borrowed(version));
        }
        let record = self
            .version(identity.case_id(), identity.version_id())?
            .ok_or(LineageRepoError::NotFound("assertion reference"))?;
        if record.version.identity() != identity {
            return Err(LineageRepoError::Binding("assertion logical key"));
        }
        Ok(Cow::Owned(record.version))
    }

    pub(super) fn assertion_subject(
        &self,
        identity: &AssertionIdentity,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT assertion.logical_key,reference.reference_json
             FROM provenance_assertion_versions AS assertion
             JOIN lineage_evidence_refs AS reference ON reference.case_id=assertion.case_id
                AND reference.ref_id=assertion.subject_ref_id
             WHERE assertion.case_id=?1 AND assertion.version_id=?2",
                params![identity.case_id(), identity.version_id()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if row.is_none() {
            return self
                .archive_version(identity.case_id(), identity.version_id())?
                .map(|record| {
                    if record.version.identity() != identity {
                        return Err(LineageRepoError::Conflict("archive assertion identity"));
                    }
                    Ok(record.version.definition().subject.clone())
                })
                .transpose();
        }
        row.map(|(logical_key, json)| {
            if logical_key != identity.logical_key() {
                return Err(LineageRepoError::Conflict("assertion logical key"));
            }
            storage::decode(&json)
        })
        .transpose()
    }

    pub(super) fn sql_version(
        &self,
        case_id: &str,
        version_id: &str,
    ) -> LineageRepoResult<Option<AssertionVersionRecord>> {
        storage::text(case_id)?;
        storage::text(version_id)?;
        let row: Option<(String, String, u64)> = self
            .conn
            .prepare_cached(
                "SELECT version_json,relation_kind,ledger_sequence FROM provenance_assertion_versions
                 WHERE case_id=?1 AND version_id=?2",
            )?
            .query_row(params![case_id, version_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        row.map(|row| Self::decode_sql_version(case_id, version_id, row))
            .transpose()
    }

    pub(super) fn decode_sql_version(
        case_id: &str,
        version_id: &str,
        (json, relation, ledger_sequence): (String, String, u64),
    ) -> LineageRepoResult<AssertionVersionRecord> {
        let version: AssertionSemanticVersion = storage::decode(&json)?;
        if version.identity().case_id() != case_id || version.identity().version_id() != version_id
        {
            return Err(LineageRepoError::Conflict("assertion identity"));
        }
        Ok(AssertionVersionRecord {
            version,
            relation: storage::decode_tag(&relation)?,
            ledger_sequence,
        })
    }

    pub fn version(
        &self,
        case_id: &str,
        version_id: &str,
    ) -> LineageRepoResult<Option<AssertionVersionRecord>> {
        match self.sql_version(case_id, version_id)? {
            Some(record) => Ok(Some(record)),
            None => self.archive_version(case_id, version_id),
        }
    }

    pub fn support_group(
        &self,
        case_id: &str,
        group_id: &str,
    ) -> LineageRepoResult<Option<SupportGroup>> {
        storage::text(case_id)?;
        storage::text(group_id)?;
        self.conn
            .query_row(
                "SELECT group_json FROM evidence_support_groups WHERE case_id=?1 AND group_id=?2",
                params![case_id, group_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|json| {
                let group: SupportGroup = storage::decode(&json)?;
                if group.case_id() != case_id || group.canonical_id()? != group_id {
                    return Err(LineageRepoError::Conflict("support group identity"));
                }
                Ok(group)
            })
            .transpose()
    }

    pub fn history(
        &self,
        case_id: &str,
        logical_key: &str,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<AssertionVersionRecord>> {
        storage::consistent_read(self.conn, || {
            self.version_history_page(case_id, logical_key, snapshot, page)
        })
    }

    fn version_history_page(
        &self,
        case_id: &str,
        logical_key: &str,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<AssertionVersionRecord>> {
        self.require_query_case(case_id, snapshot)?;
        storage::text(logical_key)?;
        let fingerprint = canonical_blake3(
            "lineage-version-history-query-v1",
            &(snapshot, logical_key, page.limit, page.max_bytes),
        )?;
        page.validate(&fingerprint, snapshot.high_water())?;
        let (after, after_id) = page.after();
        self.merged_page(Lookup{case:case_id,index:Index::Head,key:logical_key,source:None},
            "SELECT ledger_sequence,version_id,length(CAST(version_json AS BLOB)),version_json,relation_kind
             FROM provenance_assertion_versions WHERE case_id=?1 AND logical_key=?2 AND ledger_sequence<=?3
                AND (ledger_sequence>?4 OR (ledger_sequence=?4 AND version_id>?5))
             ORDER BY ledger_sequence,version_id LIMIT ?6",
            params![case_id,logical_key,snapshot.high_water(),after,after_id,u32::from(page.limit)+1],
            &page, snapshot.high_water(), fingerprint, |row| {
                let json: String = row.get(3)?;
                let relation: String = row.get(4)?;
                Ok(AssertionVersionRecord {
                    version: storage::decode(&json)?,
                    relation: storage::decode_tag(&relation)?,
                    ledger_sequence: row.get(0)?,
                })
            },|r,ledger_sequence| {
                if !r.first_publication {return Ok(vec![]);}
                let bytes=storage::encode(&r.version)?.len();
                Ok(vec![(r.version.identity().version_id().into(),bytes,AssertionVersionRecord {
                    version:r.version,relation:r.relation,ledger_sequence
                })])
            },
        )
    }

    pub fn head_history(
        &self,
        case_id: &str,
        logical_key: &str,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<AssertionHeadChange>> {
        storage::consistent_read(self.conn, || {
            self.head_history_page(case_id, logical_key, snapshot, page)
        })
    }

    fn head_history_page(
        &self,
        case_id: &str,
        logical_key: &str,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<AssertionHeadChange>> {
        self.require_query_case(case_id, snapshot)?;
        storage::text(logical_key)?;
        let fingerprint = canonical_blake3(
            "lineage-head-history-query-v1",
            &(snapshot, logical_key, page.limit, page.max_bytes),
        )?;
        page.validate(&fingerprint, snapshot.high_water())?;
        let (after, after_id) = page.after();
        self.merged_page(Lookup{case:case_id,index:Index::Head,key:logical_key,source:None},
            "SELECT ledger_sequence,version_id,
                length(CAST(version_id AS BLOB))+COALESCE(length(CAST(previous_version_id AS BLOB)),0)+128,
                previous_version_id
             FROM provenance_assertion_head_history WHERE case_id=?1 AND logical_key=?2 AND ledger_sequence<=?3
                AND (ledger_sequence>?4 OR (ledger_sequence=?4 AND version_id>?5))
             ORDER BY ledger_sequence,version_id LIMIT ?6",
            params![case_id,logical_key,snapshot.high_water(),after,after_id,u32::from(page.limit)+1],
            &page, snapshot.high_water(), fingerprint, |row| {
                let version: String = row.get(1)?;
                let previous: Option<String> = row.get(3)?;
                Ok(AssertionHeadChange {
                    identity: AssertionIdentity::new(case_id,logical_key,version)?,
                    previous: previous.map(|id| AssertionIdentity::new(case_id,logical_key,id)).transpose()?,
                    ledger_sequence: row.get(0)?,
                })
            },|r,ledger_sequence| {
                if !r.head_changed() {return Ok(vec![]);}
                let id=r.version.identity().version_id();
                let bytes=id.len()+r.previous.as_ref().map_or(0,|p| p.version_id().len())+128;
                Ok(vec![(id.into(),bytes,AssertionHeadChange {
                    identity:r.version.identity().clone(),previous:r.previous,ledger_sequence
                })])
            },
        )
    }

    pub(super) fn require_query_case(
        &self,
        case_id: &str,
        snapshot: &LineageSnapshot,
    ) -> LineageRepoResult<()> {
        if case_id != snapshot.case_id() {
            return Err(LineageRepoError::Binding("query case"));
        }
        self.validate_snapshot(snapshot)
    }
}
