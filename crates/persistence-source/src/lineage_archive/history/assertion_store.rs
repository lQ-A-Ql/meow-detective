use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::evidence_lineage::{AssertionIdentity, LineageRelationKind};
use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    HistoricalAssertion, LineageArchiveRegistration as Registration,
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;

use super::super::{reader::scratch::ScratchSqlite, scan, Error, Index, Result};
use super::{validate_registrations, HistoryKeys, HistoryScopeKey, MAX_HISTORY_MEMO_SCOPES};

const CACHE_KIB: u32 = 32_768;
const SCHEMA_SQL: &str = "
    CREATE TABLE heads(
        id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        case_id TEXT NOT NULL,
        version_id TEXT NOT NULL,
        content_sha256 TEXT NOT NULL,
        relation INTEGER NOT NULL,
        PRIMARY KEY(id, seq, ordinal)
    ) WITHOUT ROWID;
    CREATE TABLE versions(
        id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        case_id TEXT NOT NULL,
        logical_key TEXT NOT NULL,
        content_sha256 TEXT NOT NULL,
        relation INTEGER NOT NULL,
        PRIMARY KEY(id, seq, ordinal)
    ) WITHOUT ROWID;
";

#[derive(Deserialize)]
struct AssertionHeader<'a> {
    #[serde(borrow)]
    version: HeaderVersion<'a>,
    relation: LineageRelationKind,
    #[serde(borrow)]
    execution: HeaderExecution<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeaderVersion<'a> {
    #[serde(borrow)]
    identity: HeaderIdentity<'a>,
    #[serde(borrow)]
    content_sha256: Cow<'a, str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeaderIdentity<'a> {
    #[serde(borrow)]
    case_id: Cow<'a, str>,
    #[serde(borrow)]
    logical_key: Cow<'a, str>,
    #[serde(borrow)]
    version_id: Cow<'a, str>,
}

#[derive(Deserialize)]
struct HeaderExecution<'a> {
    #[serde(borrow)]
    verification: HeaderVerification<'a>,
}

#[derive(Deserialize)]
struct HeaderVerification<'a> {
    #[serde(borrow)]
    receipt: HeaderReceipt<'a>,
}

#[derive(Deserialize)]
struct HeaderReceipt<'a> {
    #[serde(borrow)]
    id: Cow<'a, str>,
}

fn encode_relation(relation: LineageRelationKind) -> u8 {
    match relation {
        LineageRelationKind::ContentDependency => 0,
        LineageRelationKind::RequiredInput => 1,
        LineageRelationKind::SelectedReplica => 2,
        LineageRelationKind::NativeRecovery => 3,
        LineageRelationKind::Observation => 4,
        LineageRelationKind::DeploymentControl => 5,
        LineageRelationKind::Corroboration => 6,
        LineageRelationKind::Conflict => 7,
    }
}

fn decode_relation(code: u8) -> Result<LineageRelationKind> {
    match code {
        0 => Ok(LineageRelationKind::ContentDependency),
        1 => Ok(LineageRelationKind::RequiredInput),
        2 => Ok(LineageRelationKind::SelectedReplica),
        3 => Ok(LineageRelationKind::NativeRecovery),
        4 => Ok(LineageRelationKind::Observation),
        5 => Ok(LineageRelationKind::DeploymentControl),
        6 => Ok(LineageRelationKind::Corroboration),
        7 => Ok(LineageRelationKind::Conflict),
        _ => Err(Error::Conflict("archive history relation")),
    }
}

struct AssertionHistoryStore {
    scratch: ScratchSqlite,
}

impl AssertionHistoryStore {
    fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            scratch: ScratchSqlite::open(root, CACHE_KIB, SCHEMA_SQL)?,
        })
    }

    fn append_archive(
        &mut self,
        snapshot: &SourceReadSnapshot,
        registration: &Registration,
        keys: &mut HistoryKeys,
        check: impl Fn() -> Result<()>,
    ) -> Result<()> {
        let seal = &registration.seal;
        let seq =
            i64::try_from(registration.sequence).map_err(|_| Error::Invalid("archive sequence"))?;
        super::store::verify_indexes(snapshot, seal, &check)?;
        let tx = self.scratch.connection.transaction()?;
        {
            let mut insert_head = tx.prepare_cached(
                "INSERT INTO heads(id, seq, ordinal, case_id, version_id, content_sha256, relation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let mut insert_version = tx.prepare_cached(
                "INSERT INTO versions(id, seq, ordinal, case_id, logical_key, content_sha256, relation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            scan::verify_record_bytes_with_ordinal(snapshot, seal, |ordinal, bytes| {
                check()?;
                let header: AssertionHeader<'_> = serde_json::from_slice(bytes)?;
                if header.execution.verification.receipt.id.as_ref() != seal.receipt_id {
                    return Err(Error::Conflict("archive execution receipt"));
                }
                let ord = i64::try_from(ordinal).map_err(|_| Error::Invalid("archive ordinal"))?;
                let id = &header.version.identity;
                let rel = encode_relation(header.relation);
                keys.remember(Index::Head, id.logical_key.as_ref());
                keys.remember(Index::Version, id.version_id.as_ref());
                insert_head.execute(params![
                    id.logical_key.as_ref(),
                    seq,
                    ord,
                    id.case_id.as_ref(),
                    id.version_id.as_ref(),
                    header.version.content_sha256.as_ref(),
                    rel
                ])?;
                insert_version.execute(params![
                    id.version_id.as_ref(),
                    seq,
                    ord,
                    id.case_id.as_ref(),
                    id.logical_key.as_ref(),
                    header.version.content_sha256.as_ref(),
                    rel
                ])?;
                Ok(())
            })?;
        }
        check()?;
        tx.commit()?;
        Ok(())
    }

    fn lookup(
        &self,
        index: Index,
        id: &str,
        max_sequence: i64,
    ) -> Result<Option<HistoricalAssertion>> {
        let sql = match index {
            Index::Head => {
                "SELECT case_id, version_id, content_sha256, relation FROM heads
                 WHERE id = ?1 AND seq <= ?2
                 ORDER BY seq DESC, ordinal DESC
                 LIMIT 1"
            }
            Index::Version => {
                "SELECT case_id, logical_key, content_sha256, relation FROM versions
                 WHERE id = ?1 AND seq <= ?2
                 ORDER BY seq ASC, ordinal ASC
                 LIMIT 1"
            }
            _ => return Err(Error::Invalid("archive history index")),
        };
        let row: Option<(String, String, String, u8)> = self
            .scratch
            .connection
            .prepare_cached(sql)?
            .query_row(params![id, max_sequence], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .optional()?;
        row.map(|(case_id, other_id, content_sha256, relation)| {
            let identity = match index {
                Index::Head => AssertionIdentity::new(case_id, id, other_id)?,
                _ => AssertionIdentity::new(case_id, other_id, id)?,
            };
            Ok(HistoricalAssertion {
                identity,
                content_sha256,
                relation: decode_relation(relation)?,
            })
        })
        .transpose()
    }
}

pub(in crate::lineage_archive) struct AssertionArchiveHistory {
    max_sequence: i64,
    keys: Rc<HistoryKeys>,
    store: Option<Rc<RefCell<AssertionHistoryStore>>>,
}

impl AssertionArchiveHistory {
    pub(in crate::lineage_archive) fn lookup(
        &mut self,
        index: Index,
        id: &str,
    ) -> Result<Option<HistoricalAssertion>> {
        if !matches!(index, Index::Head | Index::Version) {
            return Err(Error::Invalid("archive history index"));
        }
        if self.keys.excludes(index, id) {
            return Ok(None);
        }
        let Some(store) = self.store.as_ref() else {
            return Ok(None);
        };
        store.borrow().lookup(index, id, self.max_sequence)
    }
}

struct AssertionScopeEntry {
    registrations: Vec<Registration>,
    keys: Rc<HistoryKeys>,
    store: Option<Rc<RefCell<AssertionHistoryStore>>>,
}

struct PreparedAssertionScope {
    keys: Rc<HistoryKeys>,
    store: Rc<RefCell<AssertionHistoryStore>>,
    reused: usize,
    scanned: usize,
    retain_longer: bool,
}

#[derive(Default)]
pub(in crate::lineage_archive) struct AssertionHistoryMemo {
    entries: HashMap<HistoryScopeKey, AssertionScopeEntry>,
    order: VecDeque<HistoryScopeKey>,
}

impl AssertionHistoryMemo {
    pub(in crate::lineage_archive) fn prepare(
        &mut self,
        root: &Path,
        store: Arc<SourceStore>,
        registrations: Vec<Registration>,
        cancel: &AtomicBool,
    ) -> Result<AssertionArchiveHistory> {
        let check = || {
            if cancel.load(Ordering::Acquire) {
                Err(Error::Database(persistence_sqlite::DbError::ReadCancelled))
            } else {
                Ok(())
            }
        };
        check()?;
        let Some(first) = registrations.first().map(|entry| &entry.seal) else {
            return Ok(AssertionArchiveHistory {
                max_sequence: 0,
                keys: Rc::new(HistoryKeys::new()),
                store: None,
            });
        };
        let max_sequence = i64::try_from(
            registrations
                .last()
                .expect("nonempty registrations")
                .sequence,
        )
        .map_err(|_| Error::Invalid("archive sequence"))?;
        let scope = (first.source_id.clone(), first.revision, first.kind.clone());
        let snapshot = store.database().read_snapshot();
        validate_registrations(&snapshot, first, &registrations, check)?;
        let prepared = self.build_or_reuse(root, &snapshot, &scope, &registrations, check)?;
        drop(snapshot);
        check()?;
        self.record_scope_entry(
            scope,
            &registrations,
            Rc::clone(&prepared.keys),
            Some(Rc::clone(&prepared.store)),
            prepared.retain_longer,
        );
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveAssertionHistory",
            reused_archives = prepared.reused, scanned_archives = prepared.scanned,
            "prepared compact historical assertion index");
        Ok(AssertionArchiveHistory {
            max_sequence,
            keys: prepared.keys,
            store: Some(prepared.store),
        })
    }

    fn build_or_reuse(
        &self,
        root: &Path,
        snapshot: &SourceReadSnapshot,
        scope: &HistoryScopeKey,
        registrations: &[Registration],
        check: impl Fn() -> Result<()>,
    ) -> Result<PreparedAssertionScope> {
        let previous = self.entries.get(scope);
        let prefix = previous.map_or(0, |entry| {
            entry
                .registrations
                .iter()
                .zip(registrations)
                .take_while(|(stored, current)| stored == current)
                .count()
        });
        if let Some(entry) =
            previous.filter(|entry| prefix == registrations.len() && entry.store.is_some())
        {
            return Ok(PreparedAssertionScope {
                keys: Rc::clone(&entry.keys),
                store: Rc::clone(entry.store.as_ref().expect("checked store")),
                reused: prefix,
                scanned: 0,
                retain_longer: entry.registrations.len() > prefix,
            });
        }
        let can_extend = previous.is_some_and(|entry| {
            prefix > 0 && prefix == entry.registrations.len() && entry.store.is_some()
        });
        let (mut keys, history_store, start) = if can_extend {
            let entry = previous.expect("previous scope entry");
            (
                (*entry.keys).clone(),
                Rc::clone(entry.store.as_ref().expect("checked store")),
                prefix,
            )
        } else {
            (
                HistoryKeys::new(),
                Rc::new(RefCell::new(AssertionHistoryStore::open(root)?)),
                0,
            )
        };
        for registration in &registrations[start..] {
            history_store
                .borrow_mut()
                .append_archive(snapshot, registration, &mut keys, &check)?;
        }
        Ok(PreparedAssertionScope {
            keys: Rc::new(keys),
            store: history_store,
            reused: start,
            scanned: registrations.len() - start,
            retain_longer: false,
        })
    }

    fn record_scope_entry(
        &mut self,
        scope: HistoryScopeKey,
        registrations: &[Registration],
        keys: Rc<HistoryKeys>,
        store: Option<Rc<RefCell<AssertionHistoryStore>>>,
        retain_longer: bool,
    ) {
        self.order.retain(|existing| existing != &scope);
        if retain_longer {
            self.order.push_back(scope);
            return;
        }
        if !self.entries.contains_key(&scope) && self.entries.len() >= MAX_HISTORY_MEMO_SCOPES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.order.push_back(scope.clone());
        self.entries.insert(
            scope,
            AssertionScopeEntry {
                registrations: registrations.to_vec(),
                keys,
                store,
            },
        );
    }
}
