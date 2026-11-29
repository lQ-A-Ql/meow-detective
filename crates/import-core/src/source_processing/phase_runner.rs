use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, OnceLock,
    },
    thread,
    time::Duration,
};

use domain::DataSourceId;
use persistence_sqlite::{
    repositories::processing_phase_repo::{
        DataSourceProcessingPhaseRepo, ProcessingPhase, ProcessingPhaseClaim,
        ProcessingPhaseCompletion, ProcessingPhaseTransition,
    },
    DbError,
};

use super::{
    fingerprint::{phase_input_fingerprint, PROCESSING_PHASE_VERSION},
    outcome::DerivedFinalizationPhaseOutcome,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessingPhaseAttempt {
    phase: ProcessingPhase,
    attempt_id: String,
    owner_id: String,
    version: u32,
    input_fingerprint: String,
}

pub struct ProcessingPhaseHeartbeat {
    stop: Option<mpsc::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
    lease_lost: Arc<AtomicBool>,
}

impl ProcessingPhaseHeartbeat {
    fn inactive() -> Self {
        Self {
            stop: None,
            worker: None,
            lease_lost: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn lease_lost(&self) -> bool {
        self.lease_lost.load(Ordering::Acquire)
    }
}

impl Drop for ProcessingPhaseHeartbeat {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                tracing::warn!("Derived-source processing heartbeat worker panicked");
            }
        }
    }
}

impl ProcessingPhaseAttempt {
    pub(super) fn phase(&self) -> ProcessingPhase {
        self.phase
    }

    pub fn attempt_id(&self) -> &str {
        &self.attempt_id
    }

    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhaseClaim {
    Acquired(ProcessingPhaseAttempt),
    Ready(DerivedFinalizationPhaseOutcome),
    Busy(DerivedFinalizationPhaseOutcome),
}

pub struct ProcessingPhaseRunner<'a> {
    case_conn: &'a rusqlite::Connection,
    repo: DataSourceProcessingPhaseRepo<'a>,
    data_source_id: &'a DataSourceId,
    identity_seed: &'a str,
    owner_id: &'static str,
}

impl<'a> ProcessingPhaseRunner<'a> {
    pub fn new(
        case_conn: &'a rusqlite::Connection,
        data_source_id: &'a DataSourceId,
        identity_seed: &'a str,
    ) -> Self {
        Self {
            case_conn,
            repo: DataSourceProcessingPhaseRepo::new(case_conn),
            data_source_id,
            identity_seed,
            owner_id: process_owner_id(),
        }
    }

    pub fn claim(&self, phase: ProcessingPhase) -> Result<PhaseClaim, DbError> {
        let input_fingerprint = phase_input_fingerprint(self.identity_seed, phase);
        let claim = self.repo.claim(
            self.data_source_id,
            phase,
            PROCESSING_PHASE_VERSION,
            &input_fingerprint,
            self.owner_id,
        )?;
        Ok(match claim {
            ProcessingPhaseClaim::Acquired(record) => {
                let attempt_id = record.attempt_id.clone().ok_or_else(|| {
                    DbError::System("claimed processing phase has no attempt ID".to_string())
                })?;
                PhaseClaim::Acquired(ProcessingPhaseAttempt {
                    phase,
                    attempt_id,
                    owner_id: self.owner_id.to_owned(),
                    version: record.version,
                    input_fingerprint: record.input_fingerprint,
                })
            }
            ProcessingPhaseClaim::Ready(record) => PhaseClaim::Ready(outcome_from_record(record)),
            ProcessingPhaseClaim::Busy(record) => PhaseClaim::Busy(outcome_from_record(record)),
        })
    }

    pub(super) fn data_source_id(&self) -> &str {
        &self.data_source_id.0
    }

    pub(super) fn input_fingerprint(&self, phase: ProcessingPhase) -> String {
        phase_input_fingerprint(self.identity_seed, phase)
    }

    pub fn start_heartbeat(
        &self,
        attempt: &ProcessingPhaseAttempt,
    ) -> Result<ProcessingPhaseHeartbeat, DbError> {
        self.start_heartbeat_with_interval(attempt, Duration::from_secs(30))
    }

    pub(super) fn start_heartbeat_with_interval(
        &self,
        attempt: &ProcessingPhaseAttempt,
        interval: Duration,
    ) -> Result<ProcessingPhaseHeartbeat, DbError> {
        let Some(db_path) = main_database_path(self.case_conn)? else {
            return Ok(ProcessingPhaseHeartbeat::inactive());
        };
        let connection = persistence_sqlite::open_existing(&db_path)?;
        let data_source_id = self.data_source_id.clone();
        let phase = attempt.phase;
        let version = attempt.version;
        let input_fingerprint = attempt.input_fingerprint.clone();
        let owner_id = attempt.owner_id.clone();
        let attempt_id = attempt.attempt_id.clone();
        let lease_lost = Arc::new(AtomicBool::new(false));
        let worker_lease_lost = Arc::clone(&lease_lost);
        let (stop_tx, stop_rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name(format!("derived-phase-heartbeat-{}", phase.as_str()))
            .spawn(move || {
                let repo = DataSourceProcessingPhaseRepo::new(&connection);
                loop {
                    match stop_rx.recv_timeout(interval) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Err(error) = repo.heartbeat(
                                &data_source_id,
                                phase,
                                version,
                                &input_fingerprint,
                                &owner_id,
                                &attempt_id,
                            ) {
                                worker_lease_lost.store(true, Ordering::Release);
                                tracing::warn!(
                                    data_source_id = %data_source_id.0,
                                    phase = %phase,
                                    error = %error,
                                    "Derived-source processing heartbeat failed"
                                );
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(DbError::Io)?;
        Ok(ProcessingPhaseHeartbeat {
            stop: Some(stop_tx),
            worker: Some(worker),
            lease_lost,
        })
    }

    pub fn ready(
        &self,
        attempt: &ProcessingPhaseAttempt,
        stats_json: &str,
    ) -> Result<DerivedFinalizationPhaseOutcome, DbError> {
        let input_fingerprint = phase_input_fingerprint(self.identity_seed, attempt.phase);
        let record = self.repo.finish(
            self.data_source_id,
            attempt.phase,
            ProcessingPhaseCompletion::new(
                PROCESSING_PHASE_VERSION,
                &input_fingerprint,
                self.owner_id,
                &attempt.attempt_id,
                ProcessingPhaseTransition::ready(stats_json),
            ),
        )?;
        Ok(outcome_from_record(record))
    }

    pub fn refresh(&self, attempt: &ProcessingPhaseAttempt) -> Result<(), DbError> {
        let input_fingerprint = phase_input_fingerprint(self.identity_seed, attempt.phase);
        self.repo
            .heartbeat(
                self.data_source_id,
                attempt.phase,
                PROCESSING_PHASE_VERSION,
                &input_fingerprint,
                self.owner_id,
                &attempt.attempt_id,
            )
            .map(|_| ())
    }

    pub fn failed(
        &self,
        attempt: &ProcessingPhaseAttempt,
        error: &str,
    ) -> Result<DerivedFinalizationPhaseOutcome, DbError> {
        let input_fingerprint = phase_input_fingerprint(self.identity_seed, attempt.phase);
        let record = self.repo.finish(
            self.data_source_id,
            attempt.phase,
            ProcessingPhaseCompletion::new(
                PROCESSING_PHASE_VERSION,
                &input_fingerprint,
                self.owner_id,
                &attempt.attempt_id,
                ProcessingPhaseTransition::failed("{}", error),
            ),
        )?;
        Ok(outcome_from_record(record))
    }

    pub fn deferred(
        &self,
        attempt: &ProcessingPhaseAttempt,
        stats_json: &str,
        reason: &str,
    ) -> Result<DerivedFinalizationPhaseOutcome, DbError> {
        let input_fingerprint = phase_input_fingerprint(self.identity_seed, attempt.phase);
        let record = self.repo.finish(
            self.data_source_id,
            attempt.phase,
            ProcessingPhaseCompletion::new(
                PROCESSING_PHASE_VERSION,
                &input_fingerprint,
                self.owner_id,
                &attempt.attempt_id,
                ProcessingPhaseTransition::deferred(stats_json, Some(reason)),
            ),
        )?;
        Ok(outcome_from_record(record))
    }
}

fn main_database_path(connection: &rusqlite::Connection) -> Result<Option<PathBuf>, DbError> {
    let path = connection.query_row(
        "SELECT file FROM pragma_database_list WHERE name = 'main'",
        [],
        |row| row.get::<_, String>(0),
    )?;
    if path.is_empty() || path == ":memory:" {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(path)))
    }
}

fn process_owner_id() -> &'static str {
    static OWNER_ID: OnceLock<String> = OnceLock::new();
    OWNER_ID
        .get_or_init(|| {
            source_kernel::task_runtime::process_owner::current_owner()
                .expect("processing execution requires a current process identity")
        })
        .as_str()
}

pub fn heartbeat_record(
    connection: &rusqlite::Connection,
    record: &persistence_sqlite::repositories::processing_phase_repo::DataSourceProcessingPhaseRecord,
) -> Result<ProcessingPhaseHeartbeat, DbError> {
    let attempt = ProcessingPhaseAttempt {
        phase: record.phase,
        attempt_id: record
            .attempt_id
            .clone()
            .ok_or_else(|| DbError::System("Processing attempt identity is missing".into()))?,
        owner_id: record
            .owner_id
            .clone()
            .ok_or_else(|| DbError::System("Processing owner identity is missing".into()))?,
        version: record.version,
        input_fingerprint: record.input_fingerprint.clone(),
    };
    ProcessingPhaseRunner::new(
        connection,
        &record.data_source_id,
        &record.input_fingerprint,
    )
    .start_heartbeat(&attempt)
}

fn outcome_from_record(
    record: persistence_sqlite::repositories::processing_phase_repo::DataSourceProcessingPhaseRecord,
) -> DerivedFinalizationPhaseOutcome {
    DerivedFinalizationPhaseOutcome {
        phase: record.phase,
        state: record.state,
        stats_json: record.stats_json,
        error: record.last_error,
    }
}
