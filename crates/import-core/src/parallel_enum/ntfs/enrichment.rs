use super::arena::{Arena, Fact};
use crate::import_pipeline::profile::{Counters, PhaseRecorder};
use crate::parallel_enum::ParallelEnumError as Error;
use domain::import::benchmark::ImportBenchmarkPhase as Phase;
use evidence_access::structure_access::{MftRecord, NtfsDirectoryEntry, NtfsReader};
use evidence_core::{EvidenceReader, EvidenceReaderFactory};
use source_kernel::resources::{current_pool, ResourceError, Resources};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::AtomicBool;

pub(super) struct ReadPlan<'a> {
    pub factory: Option<&'a dyn EvidenceReaderFactory>,
    pub workers: usize,
    pub offset: u64,
    pub cancel: &'a AtomicBool,
    pub deadline: Option<u64>,
}

impl ReadPlan<'_> {
    pub(super) fn complete(
        &self,
        arena: &mut Arena,
        reader: Box<dyn EvidenceReader>,
        profile: &mut PhaseRecorder,
    ) -> Result<(), Error> {
        let candidates = arena
            .facts
            .iter()
            .filter(|f| f.record.has_attribute_list && !f.record.is_dir)
            .map(|f| f.record.record_number)
            .collect::<VecDeque<_>>();
        let directories = usize::try_from(arena.stats.dir_count)
            .map_err(|_| Error::MftResourceLimit("directory count"))?;
        let useful_readers = directories.max(candidates.len()).div_ceil(8).max(1);
        let mut readers = profile.measure(Phase::MftDirReaderBuild, || {
            self.readers(reader, useful_readers)
        })?;
        profile.count(
            Phase::MftDirReaderBuild,
            Counters {
                builds: readers.len() as u64,
                ..Default::default()
            },
        );
        profile.measure(Phase::MftSizeReconcile, || {
            self.visit(
                &mut readers,
                candidates,
                NtfsReader::file_size_by_inode,
                |id, size, _| arena.reconcile_size(id, size),
            )
        })?;
        profile.measure(Phase::MftDirBackfill, || {
            let mut seen = HashSet::from([5]);
            self.visit(
                &mut readers,
                VecDeque::from([5]),
                NtfsReader::list_directory_entries_with_sequence_by_inode,
                |parent, entries, pending| {
                    let Some(mut entries) = entries else {
                        arena.stats.directory_index_failures += 1;
                        return Ok(());
                    };
                    self.directory(arena, parent, &mut entries, &mut seen, pending)
                },
            )
        })
    }

    pub(super) fn directory(
        &self,
        arena: &mut Arena,
        parent: u64,
        entries: &mut Vec<(NtfsDirectoryEntry, u16)>,
        seen: &mut HashSet<u64>,
        pending: &mut VecDeque<u64>,
    ) -> Result<(), Error> {
        entries.sort_by_key(|(entry, _)| entry.mft_ref);
        let mut last = None;
        for (entry, sequence) in entries.drain(..) {
            Error::check_active(self.cancel, self.deadline)?;
            let id = entry.mft_ref;
            if entry.name.is_empty()
                || id == parent
                || id == 5
                || arena.get(id).is_some_and(|f| !f.accepts(sequence))
            {
                continue;
            }
            if entry.is_dir && seen.insert(id) {
                arena.budget.reserve(64)?;
                pending.push_back(id);
            }
            if last != Some(id) {
                insert_entry(arena, parent, entry)?;
                last = Some(id);
            }
        }
        Ok(())
    }

    fn readers(
        &self,
        primary: Box<dyn EvidenceReader>,
        useful: usize,
    ) -> Result<Vec<NtfsReader>, Error> {
        let mut readers = vec![NtfsReader::open(primary, self.offset)?];
        let Some(factory) = self.factory else {
            return Ok(readers);
        };
        let caps = factory.capabilities();
        if caps.independent_cursor && caps.stable_snapshot {
            for _ in 1..useful.min(self.workers).min(caps.max_concurrent_readers) {
                Error::check_active(self.cancel, self.deadline)?;
                match factory.try_open_reader_with_cancel(self.cancel) {
                    Ok(reader) => readers.push(NtfsReader::open(reader, self.offset)?),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(readers)
    }

    fn visit<T: Send>(
        &self,
        readers: &mut [NtfsReader],
        mut pending: VecDeque<u64>,
        read: fn(&NtfsReader, u64) -> std::io::Result<T>,
        mut consume: impl FnMut(u64, Option<T>, &mut VecDeque<u64>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if pending.is_empty() {
            return Ok(());
        }
        let pool = current_pool();
        let cancel = self.cancel;
        let deadline = self.deadline;
        if readers.len() == 1 {
            while let Some(id) = pending.pop_front() {
                consume(
                    id,
                    read_entry(&readers[0], id, cancel, deadline, read)?,
                    &mut pending,
                )?;
            }
            return Ok(());
        }
        std::thread::scope(|scope| {
            let window = readers.len() * 2;
            let (jobs, requests) = crossbeam_channel::bounded::<(u64, u64)>(window);
            let (results, replies) = crossbeam_channel::bounded(window);
            for reader in readers {
                let requests = requests.clone();
                let results = results.clone();
                let pool = pool.clone();
                std::thread::Builder::new()
                    .name("ntfs-directory".into())
                    .spawn_scoped(scope, move || {
                        let _scope = pool.enter();
                        for (position, id) in requests {
                            let result = read_entry(reader, id, cancel, deadline, read);
                            if results.send((position, id, result)).is_err() {
                                break;
                            }
                        }
                    })?;
            }
            drop(requests);
            drop(results);
            let mut done = BTreeMap::new();
            let mut issued = 0;
            let mut next = 0;
            // Each issued job reserves a result slot until consumed in traversal order.
            while !pending.is_empty() || issued != next {
                Error::check_active(cancel, deadline)?;
                while issued - next < window as u64 {
                    let Some(id) = pending.pop_front() else {
                        break;
                    };
                    jobs.send((issued, id))
                        .map_err(|_| Error::Filesystem("NTFS reader stopped".into()))?;
                    issued += 1;
                }
                let (position, id, result) = replies
                    .recv()
                    .map_err(|_| Error::Filesystem("NTFS reader stopped".into()))?;
                done.insert(position, (id, result?));
                while let Some((id, result)) = done.remove(&next) {
                    consume(id, result, &mut pending)?;
                    next += 1;
                }
            }
            Ok(())
        })
    }
}

fn read_entry<T>(
    reader: &NtfsReader,
    id: u64,
    cancel: &AtomicBool,
    deadline: Option<u64>,
    read: fn(&NtfsReader, u64) -> std::io::Result<T>,
) -> Result<Option<T>, Error> {
    use std::io::ErrorKind;
    Error::check_active(cancel, deadline)?;
    let _cpu = current_pool()
        .acquire_blocking(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            cancel,
        )
        .map_err(ResourceError::into_io)?;
    match read(reader, id) {
        Ok(value) => Ok(Some(value)),
        Err(e)
            if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::TimedOut)
                || ResourceError::find(&e).is_some() =>
        {
            Err(Error::Io(e))
        }
        Err(error) => {
            tracing::warn!(inode = id, %error, "NTFS metadata could not be read");
            Ok(None)
        }
    }
}

fn insert_entry(arena: &mut Arena, parent: u64, entry: NtfsDirectoryEntry) -> Result<(), Error> {
    let id = entry.mft_ref;
    if !arena.index.contains_key(&id) {
        arena
            .budget
            .reserve(size_of::<Fact>() * 2 + 96 + entry.name.len())?;
        if entry.is_dir {
            arena.stats.dir_count += 1;
        } else {
            arena.stats.file_count += 1;
        }
        let record = MftRecord {
            record_number: id,
            sequence_number: 0,
            parent_ref: parent,
            parent_sequence_number: 0,
            name: entry.name.clone(),
            is_dir: entry.is_dir,
            size: entry.size,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hidden: entry.hidden,
            system: entry.system,
            read_only: entry.read_only,
            encrypted: entry.encrypted,
            archive: entry.archive,
            has_attribute_list: false,
            deleted: false,
            is_valid: true,
        };
        arena.insert(record, true);
    }
    let fact = &mut arena.facts[arena.index[&id]];
    let candidate = (parent, entry.name, entry.is_dir);
    if fact
        .representative
        .as_ref()
        .is_none_or(|old| &candidate < old)
    {
        arena.budget.reserve(candidate.1.capacity())?;
        fact.representative = Some(candidate);
    }
    Ok(())
}
