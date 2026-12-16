use domain::{evidence_lineage::EvidenceRef, CaseId, DataSourceId};
use persistence_source::SourceReadAccess;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::super::CorrelationError;
use crate::result_query::{native_from_connection, storage_generation, ResultReadIdentity};
use domain::analysis_query::{CorrelationJumpTarget, CorrelationSnapshot};

pub(super) struct CorrelationReadBinding {
    artifacts: ResultReadIdentity,
    timeline: ResultReadIdentity,
}

impl CorrelationReadBinding {
    pub(super) fn capture(
        case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_id: &CaseId,
        source_id: &DataSourceId,
        source: &(impl SourceReadAccess + ?Sized),
    ) -> Result<Self, CorrelationError> {
        let (revision, _) = SourceRevisionRepo::new(case).current(&case_id.0, &source_id.0)?;
        let native = native_from_connection(source)?;
        let snapshot = native.snapshot();
        let artifacts = ResultReadIdentity::from_source(
            case,
            revision.clone(),
            native.clone(),
            native
                .artifact_cursor_revision(&snapshot)
                .map_err(|error| CorrelationError::Other(error.to_string()))?,
            "artifacts",
        )?;
        let timeline = ResultReadIdentity::from_source(
            case,
            revision,
            native.clone(),
            native
                .timeline_cursor_revision(&snapshot)
                .map_err(|error| CorrelationError::Other(error.to_string()))?,
            "timeline",
        )?;
        Ok(Self {
            artifacts,
            timeline,
        })
    }

    pub(super) fn finish(
        &self,
        case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        source: &(impl SourceReadAccess + ?Sized),
        snapshot: &mut CorrelationSnapshot,
    ) -> Result<(), CorrelationError> {
        for jump in snapshot
            .nodes
            .iter_mut()
            .flat_map(|node| &mut node.jumps)
            .chain(snapshot.leads.iter_mut().flat_map(|lead| &mut lead.jumps))
        {
            self.bind_jump(jump)?;
        }
        let native = native_from_connection(source)?;
        let current = native.snapshot();
        let generation = storage_generation(source)?;
        self.artifacts.require_current(
            case,
            &generation,
            native
                .artifact_cursor_revision(&current)
                .map_err(|error| CorrelationError::Other(error.to_string()))?,
        )?;
        self.timeline.require_current(
            case,
            &generation,
            native
                .timeline_cursor_revision(&current)
                .map_err(|error| CorrelationError::Other(error.to_string()))?,
        )?;
        Ok(())
    }

    fn bind_jump(&self, jump: &mut CorrelationJumpTarget) -> Result<(), CorrelationError> {
        let reference = match jump.route.as_str() {
            "/files" => self.artifacts.file_reference(&jump.target_id)?,
            "/artifacts" => EvidenceRef::artifact(
                self.artifacts.generation.clone(),
                domain::ArtifactId(jump.target_id.clone()),
            )
            .map_err(|error| CorrelationError::Other(error.to_string()))?,
            "/timeline" => EvidenceRef::timeline(
                self.timeline.generation.clone(),
                domain::TimelineEventId(jump.target_id.clone()),
            )
            .map_err(|error| CorrelationError::Other(error.to_string()))?,
            _ => {
                return Err(CorrelationError::InvalidInput(
                    "correlation jump route is invalid".into(),
                ))
            }
        };
        if jump
            .evidence_ref
            .as_ref()
            .is_some_and(|value| value != &reference)
        {
            return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
        }
        jump.evidence_ref = Some(reference);
        Ok(())
    }
}
