use domain::evidence_lineage::{GenerationRef, ReceiptKind, ReceiptRef};

use crate::{proto::meow::evidence::v1 as wire, CommandError};

pub fn from_proto(value: wire::ReceiptRef) -> Result<ReceiptRef, CommandError> {
    let kind = match wire::ReceiptKind::try_from(value.kind) {
        Ok(wire::ReceiptKind::ReadVerification) => ReceiptKind::ReadVerification,
        Ok(wire::ReceiptKind::SnapshotAnalysis) => ReceiptKind::SnapshotAnalysis,
        Ok(wire::ReceiptKind::SourcePublication) => ReceiptKind::SourcePublication,
        Ok(wire::ReceiptKind::ObservationPublication) => ReceiptKind::ObservationPublication,
        _ => return Err(CommandError::invalid_input("receipt kind is required")),
    };
    let generation = value
        .generation
        .ok_or_else(|| CommandError::invalid_input("receipt generation is required"))?;
    let source = generation
        .source_revision
        .ok_or_else(|| CommandError::invalid_input("receipt source revision is required"))?;
    let generation = GenerationRef::new(
        domain::structure::SourceRevisionRef {
            case_id: source.case_id,
            source_id: source.source_id,
            revision: source.revision,
        },
        generation.generation,
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    ReceiptRef::new(kind, generation, value.id)
        .map_err(|error| CommandError::invalid_input(error.to_string()))
}

pub fn to_proto(value: &ReceiptRef) -> wire::ReceiptRef {
    wire::ReceiptRef {
        kind: match value.kind() {
            ReceiptKind::ReadVerification => wire::ReceiptKind::ReadVerification,
            ReceiptKind::SnapshotAnalysis => wire::ReceiptKind::SnapshotAnalysis,
            ReceiptKind::SourcePublication => wire::ReceiptKind::SourcePublication,
            ReceiptKind::ObservationPublication => wire::ReceiptKind::ObservationPublication,
        } as i32,
        generation: Some(wire::GenerationRef {
            source_revision: Some(crate::binding::revision_to_proto(
                value.generation().source_revision(),
            )),
            generation: value.generation().generation().into(),
        }),
        id: value.id().into(),
    }
}
