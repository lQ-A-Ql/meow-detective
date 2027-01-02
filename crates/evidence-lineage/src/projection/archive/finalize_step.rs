use std::{sync::atomic::AtomicBool, time::Instant};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::ProjectionSession;
use persistence_sqlite::CaseWriteSession;

use super::super::super::{
    LineagePublicationError as Error, LineagePublicationResult as Result, RecoveredLineage,
};
use super::super::{archive_finalize, ProjectionLease};
use super::{recover_interrupted_archive, PrepareOutcome};

const MAX_ARCHIVE_FINALIZATION_RETRIES: u32 = 8;

#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_last_page(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    until: Option<Instant>,
    one_turn: bool,
) -> Result<Option<bool>> {
    let finalization = recovered
        .archive_finalization
        .as_mut()
        .ok_or(Error::Binding)?;
    if !finalization.is_prepared() {
        match finalization.prepare(connection, session, cancel, until)? {
            PrepareOutcome::Retried => {
                return record_archive_retry(
                    recovered,
                    Error::Repository(
                        persistence_sqlite::repositories::LineageRepoError::ArchiveHistoryChanged,
                    ),
                )
                .map(Some);
            }
            PrepareOutcome::Pending => return Ok(Some(false)),
            PrepareOutcome::Ready if one_turn => return Ok(Some(false)),
            PrepareOutcome::Ready => {}
        }
    }
    let current = recovered.archive_page.as_mut().ok_or(Error::Binding)?;
    let snapshot = recovered.snapshot.as_mut().ok_or(Error::Binding)?;
    let membership = snapshot.resume_page(&mut current.membership)?;
    let registered = archive_finalize::finalize_archive(
        connection,
        finalization,
        &mut recovered.claim,
        &recovered.pages,
        lease,
        policy,
        cancel,
        session,
        &current.verified,
        membership.evidence(),
    )?;
    match registered {
        archive_finalize::Registration::Committed => {
            recovered.archive_retries = 0;
            recovered.archive_finalization = None;
            Ok(None)
        }
        archive_finalize::Registration::Refresh => {
            finalization.refresh = true;
            drop(membership);
            record_archive_retry(
                recovered,
                Error::Repository(
                    persistence_sqlite::repositories::LineageRepoError::ArchiveHistoryChanged,
                ),
            )
            .map(Some)
        }
        archive_finalize::Registration::Rebuild => {
            drop(membership);
            let retries = record_archive_retry_count(
                recovered,
                Error::Repository(persistence_sqlite::repositories::LineageRepoError::HeadConflict),
            )?;
            recover_interrupted_archive(connection, recovered, lease, policy, cancel)?;
            recovered.archive_retries = retries;
            Ok(Some(true))
        }
    }
}

fn record_archive_retry(recovered: &mut RecoveredLineage, error: Error) -> Result<bool> {
    let _ = record_archive_retry_count(recovered, error)?;
    Ok(true)
}

fn record_archive_retry_count(recovered: &mut RecoveredLineage, error: Error) -> Result<u32> {
    let retries = recovered.archive_retries.saturating_add(1);
    if retries > MAX_ARCHIVE_FINALIZATION_RETRIES {
        tracing::warn!(
            retries,
            limit = MAX_ARCHIVE_FINALIZATION_RETRIES,
            %error,
            "Archive finalization exceeded retry limit"
        );
        return Err(error);
    }
    recovered.archive_retries = retries;
    Ok(retries)
}
