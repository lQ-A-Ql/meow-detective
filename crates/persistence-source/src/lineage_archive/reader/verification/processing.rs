use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use domain::evidence_lineage::{EvidenceRef, GenerationRef};
use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveRecordVerification, ArchiveSeal, ArchiveSubjectLookup,
    LineageArchiveRegistration as Registration, VerifiedArchive, VerifiedArchiveRecords,
};

use super::super::super::{
    scan::{IndexVerification, RecordScan},
    Error, Result,
};
use super::super::{
    cache::ReadView,
    prepared_lookup::PreparedIndex,
    registration::{self, RegistrationInput},
    scratch::check_cancel,
    validate_seal,
    verified_cache::VerifiedIndexCache,
    Reader,
};
use super::demand::TargetDemand;
use super::demand_outputs::{CompactOutput, CompactOutputStore, OUTPUT_BUCKETS};
use super::demand_spill::TargetRowReader;
use super::processing_body::{step_bodies, BodyState};
use super::processing_merge::{advance_merge_state, emit_trace, HitTag, MergeState, ProcStats};
use super::processing_start::start_merge_for;
use super::CommitProof;

struct EmitState {
    rows: TargetRowReader,
    ordinal: u64,
    total: u64,
    active_bucket: Option<usize>,
    loaded: HashMap<u32, Vec<CompactOutput>>,
    writer: registration::RegistrationWriter,
}

enum Phase {
    ScanTarget {
        scan: RecordScan,
        generation: Option<GenerationRef>,
        demand: Option<Box<TargetDemand>>,
        reused_targets: Option<Box<TargetDemand>>,
    },
    MergeHistory {
        reg_pos: usize,
        pending_parents: Vec<u32>,
        pending_subject_refs: Vec<u32>,
        subject_indices: Vec<u32>,
        state: MergeState,
    },
    ReadBodies {
        reg_idx: usize,
        active: Option<BodyState>,
    },
    Emit {
        state: Option<Box<EmitState>>,
    },
    VerifyTargetIndexes {
        records: Option<Box<dyn VerifiedArchiveRecords>>,
    },
}

pub(in crate::lineage_archive::reader) struct ProcessingVerification {
    root: PathBuf,
    seal: ArchiveSeal,
    case: String,
    store: Arc<SourceStore>,
    view: Rc<RefCell<Option<ReadView>>>,
    lookup: Rc<RefCell<PreparedIndex>>,
    snapshot: SourceReadSnapshot,
    epoch: u64,
    verified: Rc<VerifiedIndexCache>,
    source_regs: Vec<Registration>,
    target_indexes: Option<IndexVerification>,
    reused_target_indexes: bool,
    demand: Option<TargetDemand>,
    parent_matched: Vec<bool>,
    subject_matched: Vec<bool>,
    per_reg_hits: Vec<Vec<(u64, HitTag)>>,
    outputs: Option<CompactOutputStore>,
    phase: Phase,
    stats: ProcStats,
}

impl ProcessingVerification {
    pub(in crate::lineage_archive::reader) fn start(
        reader: &Reader,
        seal: &ArchiveSeal,
        case: &str,
        source_registrations: &[Registration],
    ) -> Result<Self> {
        let (epoch, snapshot) = reader.store.database().read_meta_snapshot();
        validate_seal(&snapshot, seal)?;
        let reused_target_indexes = reader.verified_indexes.contains(epoch, seal);
        let (_, reused_targets) = reader.verified_indexes.take_written_handoff(epoch, seal);
        let reused_typed = reused_targets.is_some();
        let source_regs = source_registrations.to_vec();
        Ok(Self {
            root: reader.root.clone(),
            seal: seal.clone(),
            case: case.to_owned(),
            store: Arc::clone(&reader.store),
            view: Rc::clone(&reader.view),
            lookup: Rc::clone(&reader.lookup),
            snapshot,
            epoch,
            verified: Rc::clone(&reader.verified_indexes),
            per_reg_hits: vec![Vec::new(); source_regs.len()],
            source_regs,
            target_indexes: (!reused_target_indexes).then(IndexVerification::default),
            reused_target_indexes,
            demand: None,
            parent_matched: Vec::new(),
            subject_matched: Vec::new(),
            outputs: None,
            phase: Phase::ScanTarget {
                scan: RecordScan::default(),
                generation: None,
                demand: None,
                reused_targets: reused_targets.map(Box::new),
            },
            stats: ProcStats {
                reused_typed_targets: reused_typed,
                ..Default::default()
            },
        })
    }

    fn require_epoch(&self) -> Result<()> {
        if self.store.database().meta_mutation_epoch() != self.epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        Ok(())
    }

    fn step_scan(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        let started = Instant::now();
        let Phase::ScanTarget {
            scan,
            generation,
            demand,
            reused_targets,
        } = &mut self.phase
        else {
            return Ok(true);
        };
        let done = scan.advance(&self.snapshot, &self.seal, until, |_, value| {
            check_cancel(cancel)?;
            self.stats.raw_record_bytes = self
                .stats
                .raw_record_bytes
                .saturating_add(value.len() as u64);
            if reused_targets.is_some() {
                return Ok(());
            }
            let record = registration::decode_registration_record(&self.seal, value)?;
            self.stats.decoded_records += 1;
            if generation.is_none() {
                let gen = record
                    .execution()
                    .verification()
                    .receipt()
                    .generation()
                    .clone();
                *demand = Some(Box::new(TargetDemand::for_verification(
                    &self.root, &self.seal, &gen,
                )));
                *generation = Some(gen);
            }
            demand.as_mut().expect("target demand").push_input(&record)
        })?;
        self.stats.scan_ns += started.elapsed().as_nanos();
        if !done {
            return Ok(false);
        }
        let mut final_demand = match reused_targets.take() {
            Some(mut pre) => {
                pre.attach_root(&self.root);
                *pre
            }
            None => *demand.take().ok_or(Error::Conflict("archive content"))?,
        };
        if final_demand.count != self.seal.count {
            return Err(Error::Conflict("archive content"));
        }
        let buckets = final_demand.take_subject_buckets();
        final_demand.release_intern_maps();
        self.stats.unique_parents = final_demand.parents.len();
        self.stats.unique_subjects = final_demand.subjects.len();
        self.parent_matched = vec![false; final_demand.parents.len()];
        self.subject_matched = vec![false; final_demand.subjects.len()];
        self.outputs = Some(CompactOutputStore::new(&self.root, buckets));
        let pending_parents = final_demand.sorted_parent_indices();
        let subject_indices = final_demand.sorted_subject_indices();
        let pending_subject_refs = subject_indices.clone();
        self.demand = Some(final_demand);
        self.phase = Phase::MergeHistory {
            reg_pos: self.source_regs.len(),
            pending_parents,
            pending_subject_refs,
            subject_indices,
            state: MergeState::Idle,
        };
        Ok(true)
    }

    fn step_merge(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        let started = Instant::now();
        let demand = self.demand.as_ref().expect("demand initialized");
        let Phase::MergeHistory {
            reg_pos,
            pending_parents,
            pending_subject_refs,
            subject_indices,
            state,
        } = &mut self.phase
        else {
            return Ok(true);
        };
        let result = (|| -> Result<bool> {
            loop {
                if matches!(state, MergeState::Idle) {
                    if *reg_pos == 0 {
                        break;
                    }
                    *reg_pos -= 1;
                    start_merge_for(
                        &self.store,
                        &self.source_regs,
                        self.epoch,
                        &self.verified,
                        &self.lookup,
                        *reg_pos,
                        demand,
                        pending_parents,
                        pending_subject_refs,
                        subject_indices,
                        state,
                        &mut self.per_reg_hits,
                        &mut self.stats,
                        cancel,
                    )?;
                }
                if !advance_merge_state(
                    state,
                    &self.store,
                    &self.source_regs,
                    self.epoch,
                    &self.verified,
                    &self.lookup,
                    demand,
                    pending_parents,
                    pending_subject_refs,
                    subject_indices,
                    &mut self.per_reg_hits,
                    &mut self.stats,
                    cancel,
                    until,
                )? {
                    return Ok(false);
                }
                if self.store.database().meta_mutation_epoch() != self.epoch {
                    return Err(Error::ArchiveHistoryChanged);
                }
            }
            Ok(true)
        })();
        self.stats.merge_ns += started.elapsed().as_nanos();
        if matches!(result, Ok(true)) {
            self.phase = Phase::ReadBodies {
                reg_idx: 0,
                active: None,
            };
        }
        result
    }

    fn step_bodies_phase(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        let started = Instant::now();
        let demand = self.demand.as_ref().expect("demand initialized");
        let outputs = self.outputs.as_mut().expect("outputs initialized");
        let Phase::ReadBodies { reg_idx, active } = &mut self.phase else {
            return Ok(true);
        };
        let done = step_bodies(
            &self.store,
            &self.view,
            &self.source_regs,
            self.epoch,
            &self.case,
            demand,
            &mut self.per_reg_hits,
            reg_idx,
            active,
            &mut self.parent_matched,
            &mut self.subject_matched,
            outputs,
            &mut self.stats,
            cancel,
            until,
        );
        self.stats.body_ns += started.elapsed().as_nanos();
        if !done? {
            return Ok(false);
        }
        self.begin_emit()
    }

    fn begin_emit(&mut self) -> Result<bool> {
        self.stats.matched_parents = self.parent_matched.iter().filter(|&&m| m).count();
        self.stats.matched_subjects = self.subject_matched.iter().filter(|&&m| m).count();
        let mut writer = registration::RegistrationWriter::open(&self.root)?;
        let execution = self
            .demand
            .as_ref()
            .expect("demand")
            .execution
            .clone()
            .ok_or(Error::Conflict("archive execution binding"))?;
        writer.set_execution(execution)?;
        let rows = self.demand.take().expect("demand").into_reader()?;
        let outputs = self.outputs.as_mut().expect("outputs");
        let loaded = if outputs.is_spilled() {
            HashMap::new()
        } else {
            outputs.load_all()?
        };
        self.phase = Phase::Emit {
            state: Some(Box::new(EmitState {
                rows,
                ordinal: 0,
                total: self.seal.count,
                active_bucket: None,
                loaded,
                writer,
            })),
        };
        Ok(true)
    }

    fn step_emit(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<Option<Box<dyn VerifiedArchiveRecords>>> {
        let started = Instant::now();
        let Phase::Emit { state } = &mut self.phase else {
            unreachable!();
        };
        let emit = state.as_mut().expect("emit state");
        let outputs = self.outputs.as_mut().expect("outputs");
        let spilled = outputs.is_spilled();
        let res = (|| -> Result<bool> {
            loop {
                if emit.ordinal.is_multiple_of(32) {
                    check_cancel(cancel)?;
                    if until.is_some_and(|end| Instant::now() >= end) {
                        return Ok(false);
                    }
                }
                if spilled {
                    let b = ((emit.ordinal.saturating_mul(OUTPUT_BUCKETS as u64))
                        / emit.total.max(1))
                    .min((OUTPUT_BUCKETS - 1) as u64) as usize;
                    if emit.active_bucket != Some(b) {
                        emit.loaded = outputs.load_bucket(b)?;
                        emit.active_bucket = Some(b);
                    }
                }
                let Some(row) = emit.rows.next_row()? else {
                    break;
                };
                let hist_parents = row
                    .slots
                    .iter()
                    .map(|slot| {
                        matches!(
                            *slot,
                            super::demand::InputSlot::Parent(idx)
                                if self.parent_matched[idx as usize]
                        )
                    })
                    .collect();
                let archived = self.subject_matched[row.subject_idx as usize].then(|| {
                    emit.loaded
                        .get(&row.subject_idx)
                        .map_or(&[][..], Vec::as_slice)
                });
                let subj = &emit.rows.subjects()[row.subject_idx as usize];
                emit.writer.push_compact_row(
                    emit.rows.generation(),
                    &row.exec_key,
                    &row.exec_ver,
                    subj.kind,
                    &subj.local_id,
                    &row.slots,
                    emit.rows.parents(),
                    emit.rows.other_inputs(),
                    hist_parents,
                    archived,
                    outputs.generations(),
                )?;
                emit.ordinal += 1;
            }
            Ok(true)
        })();
        let out = match res {
            Ok(true) => Ok(Some(Box::new(
                state.take().expect("emit").writer.finish(self.seal.count)?,
            ) as Box<dyn VerifiedArchiveRecords>)),
            Ok(false) => Ok(None),
            Err(error) => Err(error),
        };
        self.stats.emit_ns += started.elapsed().as_nanos();
        out
    }
}

impl ArchiveRecordVerification for ProcessingVerification {
    fn advance(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        _published: &mut dyn FnMut(&[&EvidenceRef]) -> Result<Vec<bool>>,
        _subjects: &mut ArchiveSubjectLookup<'_>,
    ) -> Result<Option<VerifiedArchive>> {
        check_cancel(cancel)?;
        self.require_epoch()?;
        if matches!(self.phase, Phase::ScanTarget { .. }) && !self.step_scan(cancel, until)? {
            return Ok(None);
        }
        if matches!(self.phase, Phase::MergeHistory { .. }) && !self.step_merge(cancel, until)? {
            return Ok(None);
        }
        if matches!(self.phase, Phase::ReadBodies { .. })
            && !self.step_bodies_phase(cancel, until)?
        {
            return Ok(None);
        }
        if matches!(self.phase, Phase::Emit { .. }) {
            let Some(records) = self.step_emit(cancel, until)? else {
                return Ok(None);
            };
            self.phase = Phase::VerifyTargetIndexes {
                records: Some(records),
            };
        }
        if let Some(indexes) = &mut self.target_indexes {
            let started = Instant::now();
            let done =
                indexes.advance(&self.snapshot, &self.seal, until, &|| check_cancel(cancel))?;
            self.stats.target_index_ns += started.elapsed().as_nanos();
            if !done {
                return Ok(None);
            }
        }
        self.require_epoch()?;
        self.verified.record(self.epoch, &self.seal, None);
        emit_trace(
            &self.seal,
            self.reused_target_indexes,
            self.outputs.as_ref().map_or(0, |o| o.spill_bytes),
            &self.stats,
        );
        let Phase::VerifyTargetIndexes { records } = &mut self.phase else {
            unreachable!()
        };
        Ok(Some(VerifiedArchive {
            proof: Box::new(CommitProof {
                store: Arc::clone(&self.store),
                epoch: self.epoch,
            }),
            processing: records.take(),
        }))
    }
}
