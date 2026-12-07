use import_core::application_events::{ApplicationEvent, JobChange};
use transport::{
    dto::{StructureRunSignalDto, StructureRunSignalScopeDto},
    proto::meow::events::{lifecycle::v1 as life, v1::event_frame::Payload},
};

pub(crate) fn application(event: &ApplicationEvent) -> Payload {
    match event {
        ApplicationEvent::Job {
            case_id,
            job_id,
            change,
        } => {
            let detail = match change {
                JobChange::Created(value)
                | JobChange::Started(value)
                | JobChange::Completed(value)
                | JobChange::Failed(value)
                | JobChange::Cancelled(value) => value,
            };
            let message = life::JobMessage {
                job_id: job_id.clone(),
                case_id: case_id.clone(),
                detail: detail.clone(),
            };
            match change {
                JobChange::Created(_) => Payload::JobCreated(message),
                JobChange::Started(_) => Payload::JobStarted(message),
                JobChange::Completed(_) => Payload::JobCompleted(message),
                JobChange::Failed(_) => Payload::JobFailed(message),
                JobChange::Cancelled(_) => Payload::JobCancelled(message),
            }
        }
        ApplicationEvent::TimelineUpdated {
            case_id,
            data_source_id,
        } => Payload::TimelineUpdated(life::SourceProjection {
            case_id: case_id.clone(),
            data_source_id: data_source_id.clone(),
        }),
        ApplicationEvent::CapabilityStatusChanged {
            case_id,
            data_source_id,
            capability,
            state,
            revision,
            attempt_id,
        } => Payload::CapabilityStatusChanged(life::CapabilityStatusChanged {
            case_id: case_id.clone(),
            data_source_id: data_source_id.clone(),
            capability: transport::capability::kind_to_proto(*capability) as i32,
            state: transport::capability::state_to_proto(*state) as i32,
            revision: *revision,
            attempt_id: attempt_id.clone(),
        }),
        ApplicationEvent::CapabilityProgress {
            case_id,
            data_source_id,
            capability,
            attempt_id,
            done,
            total,
            phase,
        } => Payload::CapabilityProgress(life::CapabilityProgress {
            case_id: case_id.clone(),
            data_source_id: data_source_id.clone(),
            capability: transport::capability::kind_to_proto(*capability) as i32,
            attempt_id: attempt_id.clone(),
            done: *done,
            total: *total,
            phase: phase.clone(),
        }),
        ApplicationEvent::AnalysisExtractionProgress(value) => {
            Payload::AnalysisExtractionProgress(super::analysis::extraction(value))
        }
        ApplicationEvent::StructureRunChanged(value) => {
            Payload::StructureRunChanged(structure(value))
        }
    }
}

pub(crate) fn structure(value: &StructureRunSignalDto) -> life::StructureRunChanged {
    use life::structure_run_changed::Scope;
    life::StructureRunChanged {
        case_id: value.case_id.clone(),
        run_id: value.run_id.clone(),
        attempt_id: value.attempt_id.clone(),
        attempt_number: value.attempt_number,
        sequence: value
            .sequence
            .parse()
            .expect("persisted structure event sequence"),
        scope: Some(match &value.scope {
            StructureRunSignalScopeDto::Run => Scope::Run(life::StructureRunRoot {}),
            StructureRunSignalScopeDto::Activity {
                work_key,
                subject_id,
                target_id,
            } => Scope::Activity(life::StructureRunActivity {
                work_key: work_key.clone(),
                subject_id: subject_id.clone(),
                target_id: target_id.clone(),
            }),
            StructureRunSignalScopeDto::Target { target_id } => {
                Scope::Target(life::StructureRunTarget {
                    target_id: target_id.clone(),
                })
            }
        }),
    }
}
