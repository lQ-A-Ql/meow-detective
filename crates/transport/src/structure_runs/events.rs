use super::{failures, primitives};
use crate::proto::meow::structure::events::v1 as wire;
use domain::structure_query as model;

pub(super) fn output(value: &model::RunEvent) -> wire::RunEvent {
    use wire::run_event::Event;
    wire::RunEvent {
        run_id: value.run_id.clone(),
        attempt_id: value.attempt_id.clone(),
        sequence: value.sequence,
        event: Some(match &value.event {
            model::RunEventPayload::StateChanged { state } => {
                Event::StateChanged(primitives::run_state(*state) as i32)
            }
            model::RunEventPayload::ActivityRegistered { work_key } => {
                Event::ActivityRegistered(work_key.clone())
            }
            model::RunEventPayload::ActivityStateChanged { work_key, state } => {
                Event::ActivityStateChanged(wire::ActivityStateChanged {
                    work_key: work_key.clone(),
                    state: primitives::activity_state(*state) as i32,
                })
            }
            model::RunEventPayload::TargetRecorded { target_id } => {
                Event::TargetRecorded(target_id.clone())
            }
            model::RunEventPayload::CheckpointSaved {
                work_key,
                checkpoint_id,
            } => Event::CheckpointSaved(wire::CheckpointSaved {
                work_key: work_key.clone(),
                checkpoint_id: checkpoint_id.clone(),
            }),
            model::RunEventPayload::GoalResultRecorded { result } => {
                Event::GoalResultRecorded(wire::GoalMetadata {
                    consumer_id: result.consumer_id.clone(),
                    goal: primitives::goal(result.goal) as i32,
                    profile_id: result.profile_id.clone(),
                    status: primitives::target_status(result.status) as i32,
                    error: result.error.as_ref().map(failures::goal),
                })
            }
            model::RunEventPayload::GoalSupportRecorded { support } => {
                Event::GoalSupportRecorded(wire::GoalSupport {
                    consumer_id: support.consumer_id.clone(),
                    goal: primitives::goal(support.goal) as i32,
                    profile_id: support.profile_id.clone(),
                    work_key: support.work_key.clone(),
                    evidence_id: support.evidence_id.clone(),
                })
            }
        }),
    }
}
