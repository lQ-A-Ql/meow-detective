use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use domain::evidence_lineage::{EvidenceRef, GenerationRef};
use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveRecordVerification, ArchiveSeal, ArchiveSubjectLookup, ArchiveWorkRunner,
    LineageArchiveRegistration as Registration, SerialArchiveWorkRunner, VerifiedArchive,
    VerifiedArchiveRecords,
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
use super::demand_outputs::CompactOutputStore;
use super::processing_body::{
    decode_registration_batch, step_bodies, BodyState, DECODE_BATCH_BYTES, DECODE_BATCH_ROWS,
};
use super::processing_emit::EmitState;
use super::processing_merge::{advance_merge_state, emit_trace, HitTag, MergeState, ProcStats};
use super::processing_start::start_merge_for;
use super::CommitProof;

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

    fn step_scan(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        runner: &dyn ArchiveWorkRunner,
    ) -> Result<bool> {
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
        let parallel = runner.is_parallel();
        let mut raw_batch: Vec<Vec<u8>> = Vec::new();
        let mut raw_bytes = 0usize;
        let done = scan.advance(&self.snapshot, &self.seal, until, |_, value| {
            check_cancel(cancel)?;
            self.stats.raw_record_bytes = self
                .stats
                .raw_record_bytes
                .saturating_add(value.len() as u64);
            if reused_targets.is_some() {
                return Ok(());
            }
            if !parallel {
                let record = registration::decode_registration_record(&self.seal, value)?;
                self.stats.decoded_records += 1;
                return push_decoded_record(&self.root, &self.seal, generation, demand, &record);
            }
            if !raw_batch.is_empty()
                && (raw_batch.len() >= DECODE_BATCH_ROWS
                    || raw_bytes.saturating_add(value.len()) > DECODE_BATCH_BYTES)
            {
                let decoded = decode_registration_batch(&self.seal, &raw_batch, cancel, runner)?;
                self.stats.decoded_records += decoded.len() as u64;
                push_decoded_records(&self.root, &self.seal, generation, demand, &decoded)?;
                raw_batch.clear();
                raw_bytes = 0;
            }
            raw_bytes = raw_bytes.saturating_add(value.len());
            raw_batch.push(value.to_vec());
            Ok(())
        })?;
        if !raw_batch.is_empty() {
            let decoded = decode_registration_batch(&self.seal, &raw_batch, cancel, runner)?;
            self.stats.decoded_records += decoded.len() as u64;
            push_decoded_records(&self.root, &self.seal, generation, demand, &decoded)?;
        }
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

    fn step_bodies_phase(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        runner: &dyn ArchiveWorkRunner,
    ) -> Result<bool> {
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
            runner,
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
        let demand = self.demand.take().expect("demand");
        let outputs = self.outputs.as_mut().expect("outputs");
        self.phase = Phase::Emit {
            state: Some(EmitState::begin(
                &self.root,
                self.seal.count,
                demand,
                outputs,
            )?),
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
        let outputs = self.outputs.as_mut().expect("outputs");
        let done = state.as_mut().expect("emit state").advance(
            &self.parent_matched,
            &self.subject_matched,
            outputs,
            cancel,
            until,
        );
        let out = match done {
            Ok(true) => Ok(Some(state.take().expect("emit").finish(self.seal.count)?)),
            Ok(false) => Ok(None),
            Err(error) => Err(error),
        };
        self.stats.emit_ns += started.elapsed().as_nanos();
        out
    }
}

fn push_decoded_record(
    root: &std::path::Path,
    seal: &ArchiveSeal,
    generation: &mut Option<GenerationRef>,
    demand: &mut Option<Box<TargetDemand>>,
    record: &registration::RegistrationRecord,
) -> Result<()> {
    if generation.is_none() {
        let gen = record
            .execution()
            .verification()
            .receipt()
            .generation()
            .clone();
        *demand = Some(Box::new(TargetDemand::for_verification(root, seal, &gen)));
        *generation = Some(gen);
    }
    demand.as_mut().expect("target demand").push_input(record)
}

fn push_decoded_records(
    root: &std::path::Path,
    seal: &ArchiveSeal,
    generation: &mut Option<GenerationRef>,
    demand: &mut Option<Box<TargetDemand>>,
    decoded: &[registration::RegistrationRecord],
) -> Result<()> {
    for record in decoded {
        push_decoded_record(root, seal, generation, demand, record)?;
    }
    Ok(())
}

impl ArchiveRecordVerification for ProcessingVerification {
    fn advance(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        published: &mut dyn FnMut(&[&EvidenceRef]) -> Result<Vec<bool>>,
        subjects: &mut ArchiveSubjectLookup<'_>,
    ) -> Result<Option<VerifiedArchive>> {
        self.advance_with_runner(cancel, until, published, subjects, &SerialArchiveWorkRunner)
    }

    fn advance_with_runner(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        _published: &mut dyn FnMut(&[&EvidenceRef]) -> Result<Vec<bool>>,
        _subjects: &mut ArchiveSubjectLookup<'_>,
        runner: &dyn ArchiveWorkRunner,
    ) -> Result<Option<VerifiedArchive>> {
        let turn_started = Instant::now();
        let outcome = self.advance_turn(cancel, until, runner);
        self.stats.max_turn_ns = self
            .stats
            .max_turn_ns
            .max(turn_started.elapsed().as_nanos());
        outcome
    }
}

impl ProcessingVerification {
    fn advance_turn(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        runner: &dyn ArchiveWorkRunner,
    ) -> Result<Option<VerifiedArchive>> {
        check_cancel(cancel)?;
        self.require_epoch()?;
        if matches!(self.phase, Phase::ScanTarget { .. })
            && !self.step_scan(cancel, until, runner)?
        {
            return Ok(None);
        }
        if matches!(self.phase, Phase::MergeHistory { .. }) && !self.step_merge(cancel, until)? {
            return Ok(None);
        }
        if matches!(self.phase, Phase::ReadBodies { .. })
            && !self.step_bodies_phase(cancel, until, runner)?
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
