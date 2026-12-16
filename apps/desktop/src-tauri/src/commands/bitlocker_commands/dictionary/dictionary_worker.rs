use std::path::PathBuf;
use std::sync::{atomic::AtomicBool, Arc};

use app_services::bitlocker_service::{
    self, BitLockerRuntimeContext, DictionaryAttackOutcome, DictionaryAttackProgress,
    DictionaryAttackRequest,
};
use domain::bitlocker::{BitLockerDictionaryBackend, BitLockerDictionaryPhase};
use domain::error::ServiceErrorCategory;

use crate::state::AppState;

pub(super) struct DictionaryJob {
    pub case_root: PathBuf,
    pub source: bitlocker_service::BitLockerSource,
    pub dictionary_path: PathBuf,
    pub backend: BitLockerDictionaryBackend,
    pub task_id: String,
    pub cancel_token: Arc<AtomicBool>,
}

pub(super) fn run_dictionary_attack(state: AppState, job: DictionaryJob) -> Result<(), String> {
    let result = execute(&state, &job);
    let (phase, progress) = match result {
        Ok(DictionaryAttackOutcome::Found { progress }) => {
            (BitLockerDictionaryPhase::Found, progress)
        }
        Ok(DictionaryAttackOutcome::Exhausted { progress }) => {
            (BitLockerDictionaryPhase::Exhausted, progress)
        }
        Ok(DictionaryAttackOutcome::Cancelled { progress }) => {
            (BitLockerDictionaryPhase::Cancelled, progress)
        }
        Err(error) => {
            let code = error.code().unwrap_or("BITLOCKER_DICTIONARY_FAILED");
            state.bitlocker_dictionary_attacks().finish(
                &job.task_id,
                BitLockerDictionaryPhase::Failed,
                None,
                Some(code.into()),
            );
            return Err(code.into());
        }
    };
    state.bitlocker_dictionary_attacks().finish(
        &job.task_id,
        phase,
        Some((
            progress.tested_candidates,
            progress.bytes_processed,
            progress.total_bytes,
        )),
        None,
    );
    Ok(())
}

fn execute(
    state: &AppState,
    job: &DictionaryJob,
) -> Result<DictionaryAttackOutcome, bitlocker_service::BitLockerServiceError> {
    job.source.validate()?;
    let mut connection =
        source_kernel::connection::open_existing_case_db(&job.case_root.join("app.db"))?;
    bitlocker_service::try_password_dictionary(
        DictionaryAttackRequest {
            case_conn: &mut connection,
            source: &job.source,
            dictionary_path: &job.dictionary_path,
            backend: job.backend,
            cancel_token: &job.cancel_token,
            runtimes: BitLockerRuntimeContext::new(
                state.preview_runtime(),
                state.bitlocker_runtime(),
                state.bitlocker_key_store().as_ref(),
            ),
        },
        |progress: DictionaryAttackProgress| {
            state.bitlocker_dictionary_attacks().progress(
                &job.task_id,
                progress.tested_candidates,
                progress.bytes_processed,
                progress.total_bytes,
            );
        },
    )
}
