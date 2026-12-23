use super::super::storage;
use super::super::{
    EvidenceLineageRepo, LineagePage, LineagePageCursor, LineagePageRequest, LineageRepoError,
    LineageRepoResult,
};
use super::{ArchiveSeal, Index, NativeRecord, Registration};
use rusqlite::{Params, Row};
use std::sync::OnceLock;

pub(in super::super) struct Lookup<'a> {
    pub case: &'a str,
    pub index: Index,
    pub key: &'a str,
    pub source: Option<&'a domain::structure::SourceRevisionRef>,
}

struct Page<T> {
    rows: Vec<(u64, String, T)>,
    bytes: usize,
}

impl<T> Page<T> {
    fn finish(self, more: bool, high_water: u64, fingerprint: String) -> LineagePage<T> {
        let next = if more {
            self.rows.last().map(|(seq, id, _)| LineagePageCursor {
                query_sha256: fingerprint,
                high_water,
                after_sequence: *seq,
                after_id: id.clone(),
            })
        } else {
            None
        };
        LineagePage {
            items: self.rows.into_iter().map(|(_, _, item)| item).collect(),
            next,
            high_water,
        }
    }

    fn push(
        &mut self,
        request: &LineagePageRequest,
        item: (u64, String, T),
        bytes: usize,
    ) -> LineageRepoResult<bool> {
        if self.rows.len() >= usize::from(request.limit)
            || bytes > request.max_bytes as usize - self.bytes
        {
            if self.rows.is_empty() {
                return Err(LineageRepoError::Limit("one record exceeds page bytes"));
            }
            return Ok(false);
        }
        self.bytes += bytes;
        self.rows.push(item);
        Ok(true)
    }
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(in super::super) fn archive_registration_page(
        &self,
        case: &str,
        after: u64,
        limit: u16,
    ) -> LineageRepoResult<Vec<Registration>> {
        self.archive_registration_page_in_scope(case, None, after, i64::MAX as u64, limit)
    }

    pub(super) fn archive_registration_page_in_scope(
        &self,
        case: &str,
        source: Option<(&str, u64)>,
        after: u64,
        through: u64,
        limit: u16,
    ) -> LineageRepoResult<Vec<Registration>> {
        const SELECT: &str =
            "SELECT a.intent_id,a.ledger_sequence,a.manifest_sha256,a.archive_sha256,a.fact_count,
                    a.source_id,a.source_revision,a.kind,l.details
             FROM lineage_archives a LEFT JOIN forensic_ledger l ON l.case_id=a.case_id
                AND l.sequence=a.ledger_sequence AND l.action='lineage.archive.publish' AND l.resource_id=a.intent_id
             WHERE a.case_id=?1 AND a.ledger_sequence>?2 AND a.ledger_sequence<=?3";
        static CASE_SQL: OnceLock<String> = OnceLock::new();
        static SOURCE_SQL: OnceLock<String> = OnceLock::new();
        let (sql, source_id, revision) = match source {
            Some((id, revision)) => (
                SOURCE_SQL.get_or_init(|| format!(
                    "{SELECT} AND a.source_id=?5 AND a.source_revision=?6 ORDER BY a.ledger_sequence LIMIT ?4"
                )),
                Some(id),
                Some(revision),
            ),
            None => (
                CASE_SQL.get_or_init(|| format!("{SELECT} ORDER BY a.ledger_sequence LIMIT ?4")),
                None,
                None,
            ),
        };
        let mut statement = self.conn.prepare_cached(sql)?;
        let mut rows = if source.is_some() {
            statement.query(rusqlite::params![
                case, after, through, limit, source_id, revision
            ])?
        } else {
            statement.query(rusqlite::params![case, after, through, limit])?
        };
        let mut registrations = Vec::new();
        while let Some(row) = rows.next()? {
            let seal: ArchiveSeal = storage::decode(&row.get::<_, String>(8)?)?;
            if seal.manifest != row.get::<_, String>(2)?
                || seal.root != row.get::<_, String>(3)?
                || seal.count != row.get::<_, u64>(4)?
                || seal.source_id != row.get::<_, String>(5)?
                || seal.revision != row.get::<_, u64>(6)?
                || seal.kind != row.get::<_, String>(7)?
            {
                return Err(LineageRepoError::Conflict("archive audit binding"));
            }
            registrations.push(Registration {
                intent: row.get(0)?,
                sequence: row.get(1)?,
                seal,
            });
        }
        Ok(registrations)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn merged_page<T>(
        &self,
        lookup: Lookup<'_>,
        sql: &str,
        params: impl Params,
        request: &LineagePageRequest,
        high_water: u64,
        fingerprint: String,
        decode: impl Fn(&Row<'_>) -> LineageRepoResult<T>,
        project: impl Fn(NativeRecord, u64) -> LineageRepoResult<Vec<(String, usize, T)>>,
    ) -> LineageRepoResult<LineagePage<T>> {
        let (after, after_id) = request.after();
        let mut page = Page {
            rows: vec![],
            bytes: 0,
        };
        let mut statement = self.conn.prepare_cached(sql)?;
        let mut rows = statement.query(params)?;
        let mut row = rows.next()?;
        let mut more = false;
        let scope = lookup.source.map(|s| (s.source_id.as_str(), s.revision));
        'archives: for reg in self
            .cached_archives_in_scope(lookup.case, scope, high_water)?
            .iter()
        {
            if reg.sequence < after {
                continue;
            }
            while let Some(r) = row {
                let seq = r.get::<_, u64>(0)?;
                if seq >= reg.sequence {
                    break;
                }
                if !page.push(request, (seq, r.get(1)?, decode(r)?), r.get(2)?)? {
                    more = true;
                    break 'archives;
                }
                row = rows.next()?;
            }
            let mut offset = if reg.sequence == after {
                let (ordinal, _) = after_id
                    .split_once(':')
                    .ok_or(LineageRepoError::InvalidCursor)?;
                ordinal
                    .parse::<u64>()
                    .map_err(|_| LineageRepoError::InvalidCursor)?
                    .checked_sub(1)
                    .ok_or(LineageRepoError::InvalidCursor)?
            } else {
                0
            };
            loop {
                let limit = (usize::from(request.limit) + 1 - page.rows.len()).min(16);
                let records = self
                    .reader()?
                    .scan(reg, lookup.index, lookup.key, offset, limit)?;
                let done = records.len() < limit;
                for hit in records {
                    if hit.ordinal <= offset {
                        return Err(LineageRepoError::Conflict("archive query order"));
                    }
                    offset = hit.ordinal;
                    let mut values = project(hit.record, reg.sequence)?;
                    values.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                    for (id, bytes, value) in values {
                        let key = format!("{offset:020}:{id}");
                        if reg.sequence == after && key.as_str() <= after_id {
                            continue;
                        }
                        if !page.push(request, (reg.sequence, key, value), bytes)? {
                            more = true;
                            break 'archives;
                        }
                    }
                }
                if done {
                    break;
                }
            }
        }
        while !more {
            let Some(r) = row else {
                break;
            };
            more = !page.push(request, (r.get(0)?, r.get(1)?, decode(r)?), r.get(2)?)?;
            row = rows.next()?;
        }
        Ok(page.finish(more, high_water, fingerprint))
    }
}
