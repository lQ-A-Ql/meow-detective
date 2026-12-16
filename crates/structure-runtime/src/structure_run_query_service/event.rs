use super::{Result, StructureRunQueryError};
use domain::structure_query::{GoalMetadata, GoalSupport, RunEvent, RunEventPayload};
use persistence_sqlite::repositories::RunEvent as StoredEvent;
use persistence_sqlite::repositories::RunEventRecord;

pub(super) fn project(run_id: &str, record: RunEventRecord) -> Result<RunEvent> {
    let event = match record.event {
        StoredEvent::StateChanged { state } => RunEventPayload::StateChanged { state },
        StoredEvent::ActivityRegistered { work_key } => {
            RunEventPayload::ActivityRegistered { work_key }
        }
        StoredEvent::ActivityStateChanged {
            work_key, state, ..
        } => RunEventPayload::ActivityStateChanged { work_key, state },
        StoredEvent::TargetRecorded { target_id } => RunEventPayload::TargetRecorded { target_id },
        StoredEvent::GoalResultRecorded {
            consumer_id,
            goal,
            profile_id,
            status,
            error,
        } => {
            if let Some(failure) = &error {
                validate_goal_failure(failure)?;
            }
            RunEventPayload::GoalResultRecorded {
                result: GoalMetadata {
                    consumer_id,
                    goal,
                    profile_id,
                    status,
                    error,
                },
            }
        }
        StoredEvent::GoalSupportRecorded {
            consumer_id,
            goal,
            profile_id,
            work_key,
            evidence_id,
        } => RunEventPayload::GoalSupportRecorded {
            support: GoalSupport {
                consumer_id,
                goal,
                profile_id,
                work_key,
                evidence_id,
            },
        },
        StoredEvent::CheckpointSaved {
            work_key,
            checkpoint_id,
        } => RunEventPayload::CheckpointSaved {
            work_key,
            checkpoint_id,
        },
    };
    Ok(RunEvent {
        run_id: run_id.into(),
        attempt_id: record.attempt_id,
        sequence: record.sequence,
        event,
    })
}

fn validate_goal_failure(failure: &domain::structure::StructureGoalFailure) -> Result<()> {
    use domain::structure::StructureGoalFailure;
    let valid = match failure {
        StructureGoalFailure::MissingProducer { producer_id } => matches!(
            producer_id.as_str(),
            "native-processing/process-graph"
                | "native-processing/process-platform"
                | "native-processing/process-artifacts"
                | "native-processing/process-search"
                | "native-processing/process-timeline"
                | "native-processing/process-android"
                | "ceph-osd-metadata"
                | "cephfs-namespace"
                | "kubernetes-metadata"
                | "guest-linux-artifacts"
                | "ceph-osd-metadata/analyze-published-native-state"
                | "cephfs-namespace/analyze-published-native-state"
                | "kubernetes-metadata/analyze-published-native-state"
                | "guest-linux-artifacts/analyze-published-native-state"
        ),
        StructureGoalFailure::UnsupportedPlatform { platform } => {
            matches!(
                platform.as_str(),
                "windows" | "linux" | "android" | "unknown"
            )
        }
        StructureGoalFailure::Target { failure } => failure.validate().is_ok(),
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(StructureRunQueryError::InvalidStoredRecord)
    }
}
