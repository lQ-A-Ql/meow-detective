use std::{collections::HashMap, rc::Rc, sync::atomic::AtomicBool, sync::Arc};

use domain::evidence_lineage::AssertionIdentity;
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{
    ArchiveRead, HistoricalAssertion, HistoricalAssertionLookup,
};
use rusqlite::params;

use super::super::{super::history::HistoryKeys, Reader};
use super::{check_cancel, Error, Index, PreparedIndex, Registration, Result, ScratchSqlite};

pub(super) const HEAD: u8 = 1;

struct Slot {
    number: usize,
    keys: Option<Rc<HistoryKeys>>,
}

struct History {
    store: Arc<SourceStore>,
    epoch: u64,
    locator: Rc<ScratchSqlite>,
    slots: Vec<Slot>,
}

fn select(index: &PreparedIndex, registrations: &[Registration]) -> Option<Vec<Slot>> {
    let mut entries = index.registrations.iter().enumerate();
    registrations
        .iter()
        .map(|wanted| {
            let (number, _) = entries.find(|(_, found)| *found == wanted)?;
            Some(Slot {
                number,
                keys: index.filters.get(number),
            })
        })
        .collect()
}

pub(in super::super) fn prepare(
    reader: &Reader,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<Box<dyn HistoricalAssertionLookup>> {
    check_cancel(cancel)?;
    for pair in registrations.windows(2) {
        let (left, right) = (&pair[0].seal, &pair[1].seal);
        if pair[0].sequence >= pair[1].sequence {
            return Err(Error::Conflict("archive history registration order"));
        }
        if left.source_id != right.source_id
            || left.revision != right.revision
            || left.kind != right.kind
        {
            return Err(Error::Conflict("archive history scope"));
        }
    }
    let epoch = reader.store.database().meta_mutation_epoch();
    let selected = {
        let index = reader.lookup.borrow();
        if index.verified_meta_epoch == Some(epoch) {
            select(&index, registrations)
        } else {
            None
        }
    };
    let slots = match selected {
        Some(slots) => slots,
        None => {
            reader.prepare_lookup(registrations, cancel)?;
            select(&reader.lookup.borrow(), registrations).ok_or(Error::ArchiveHistoryChanged)?
        }
    };
    let index = reader.lookup.borrow();
    let history = History {
        store: Arc::clone(&reader.store),
        epoch: index
            .verified_meta_epoch
            .ok_or(Error::ArchiveHistoryChanged)?,
        locator: Rc::clone(index.locator.as_ref().ok_or(Error::ArchiveHistoryChanged)?),
        slots,
    };
    history.require_current()?;
    Ok(Box::new(history))
}

impl HistoricalAssertionLookup for History {
    fn require_current(&self) -> Result<()> {
        if self.epoch != self.store.database().meta_mutation_epoch() {
            return Err(Error::ArchiveHistoryChanged);
        }
        Ok(())
    }

    fn lookup_many(
        &self,
        index: Index,
        ids: &[&str],
    ) -> Result<HashMap<String, HistoricalAssertion>> {
        self.require_current()?;
        let (family, order) = match index {
            Index::Head => (HEAD, "DESC"),
            Index::Version => (super::family_code(index).expect("version family"), "ASC"),
            _ => return Err(Error::Invalid("archive history index")),
        };
        let sql = format!(
            "SELECT w.key,i.assertion FROM json_each(?1) w CROSS JOIN inspection i
             WHERE i.archive=?2 AND i.ordinal=(
               SELECT ordinal FROM locations
               WHERE archive=?2 AND family=?3 AND id=w.value ORDER BY ordinal {order} LIMIT 1)"
        );
        let mut statement = self.locator.connection.prepare_cached(&sql)?;
        let mut results = HashMap::new();
        for chunk in ids.chunks(256) {
            let mut pending = chunk.to_vec();
            pending.sort_unstable();
            pending.dedup();
            for position in 0..self.slots.len() {
                let slot = match index {
                    Index::Head => &self.slots[self.slots.len() - position - 1],
                    _ => &self.slots[position],
                };
                pending.retain(|key| !results.contains_key(*key));
                if pending.is_empty() {
                    break;
                }
                let wanted: Vec<_> = pending
                    .iter()
                    .copied()
                    .filter(|id| {
                        slot.keys
                            .as_ref()
                            .is_none_or(|keys| !keys.excludes(index, id))
                    })
                    .collect();
                if wanted.is_empty() {
                    continue;
                }
                let mut rows = statement.query(params![
                    serde_json::to_string(&wanted)?,
                    slot.number,
                    family
                ])?;
                while let Some(row) = rows.next()? {
                    let id = wanted[row.get::<_, usize>(0)?];
                    let bytes = row
                        .get_ref(1)?
                        .as_blob()
                        .map_err(|_| Error::Conflict("archive assertion fields"))?;
                    let (identity, content_sha256, relation): (AssertionIdentity, String, _) =
                        serde_json::from_slice(bytes)?;
                    let actual = match index {
                        Index::Head => identity.logical_key(),
                        _ => identity.version_id(),
                    };
                    if actual != id {
                        return Err(Error::Conflict("archive history identity"));
                    }
                    results.insert(
                        id.to_owned(),
                        HistoricalAssertion {
                            identity,
                            content_sha256,
                            relation,
                        },
                    );
                }
            }
        }
        self.require_current()?;
        Ok(results)
    }
}
