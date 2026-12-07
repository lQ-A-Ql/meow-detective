use domain::evidence_task::{RegistrySessionInput, TaskInputIdentity};

use crate::{proto::meow::tasks::input::v1 as wire, CommandError};

pub(super) fn to_proto(value: TaskInputIdentity) -> Result<wire::TaskInputIdentity, CommandError> {
    use wire::task_input_identity::Identity;
    let identity = match value {
        TaskInputIdentity::Source {
            binding,
            input_fingerprint,
        } => Identity::Source(wire::SourceTaskInput {
            binding: Some(
                crate::binding::to_proto(&binding)
                    .map_err(|error| CommandError::internal(error.to_string()))?,
            ),
            input_fingerprint,
        }),
        TaskInputIdentity::RegistrySession {
            binding,
            session:
                RegistrySessionInput {
                    file_ref,
                    session_id,
                    source_fingerprint,
                },
        } => Identity::RegistrySession(wire::RegistrySessionInput {
            binding: Some(
                crate::binding::to_proto(&binding)
                    .map_err(|error| CommandError::internal(error.to_string()))?,
            ),
            file_ref: Some(
                crate::evidence_reference::to_proto(&file_ref)
                    .map_err(|error| CommandError::internal(error.to_string()))?,
            ),
            session_id,
            source_fingerprint,
        }),
    };
    Ok(wire::TaskInputIdentity {
        identity: Some(identity),
    })
}
