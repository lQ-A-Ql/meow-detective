use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef, LineageRelationKind},
    structure::SourceRevisionRef,
    FileEntryId,
};
use persistence_sqlite::repositories::ArchiveSeal;
use serde::Deserialize;

use super::super::super::{Error, Result};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InspectRecord {
    pub(super) version: InspectVersion,
    pub(super) relation: LineageRelationKind,
    pub(super) execution: InspectExecution,
    pub(super) first_publication: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InspectVersion {
    pub(super) definition: InspectDefinition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InspectDefinition {
    pub(super) subject: EvidenceRef,
    pub(super) fixed_inputs: Vec<EvidenceRef>,
}

#[derive(Deserialize)]
pub(super) struct InspectExecution {
    pub(super) subject: EvidenceRef,
    pub(super) verification: InspectVerification,
}

#[derive(Deserialize)]
pub(super) struct InspectVerification {
    pub(super) receipt: InspectReceipt,
}

#[derive(Deserialize)]
pub(super) struct InspectReceipt {
    pub(super) id: String,
}

pub(super) fn decode_inspect_record(seal: &ArchiveSeal, bytes: &[u8]) -> Result<InspectRecord> {
    let raw: InspectRecord = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    Ok(raw)
}

impl InspectRecord {
    pub(super) fn matching_reference(&self, case: &str, id: &str) -> Result<EvidenceRef> {
        for reference in std::iter::once(&self.version.definition.subject)
            .chain(&self.version.definition.fixed_inputs)
            .chain(std::iter::once(&self.execution.subject))
        {
            if reference.case_id() == case && reference.canonical_id_str() == id {
                return Ok(reference.clone());
            }
        }
        Err(Error::Conflict("archive reference identity"))
    }
}

pub(in crate::lineage_archive::reader) struct NamespaceFile {
    pub(in crate::lineage_archive::reader) generation: GenerationRef,
    pub(in crate::lineage_archive::reader) file_entry_id: FileEntryId,
}

#[derive(Deserialize)]
struct NamespaceFileRecord {
    version: NamespaceFileVersion,
    execution: InspectExecution,
}

#[derive(Deserialize)]
struct NamespaceFileVersion {
    definition: NamespaceFileDefinition,
}

#[derive(Deserialize)]
struct NamespaceFileDefinition {
    subject: FileReference,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum FileReference {
    #[serde(rename_all = "camelCase")]
    File {
        generation: GenerationRef,
        file_entry_id: FileEntryId,
    },
    #[serde(other)]
    Other,
}

pub(in crate::lineage_archive::reader) fn extract_namespace_file(
    seal: &ArchiveSeal,
    scope: &SourceRevisionRef,
    bytes: &[u8],
    id: &str,
) -> Result<NamespaceFile> {
    let raw: NamespaceFileRecord = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    let FileReference::File {
        generation,
        file_entry_id,
    } = raw.version.definition.subject
    else {
        return Err(Error::Conflict("archive reference identity"));
    };
    if generation.source_revision() != scope {
        return Err(Error::Conflict("archive reference identity"));
    }
    let canonical = EvidenceRef::file(generation.clone(), file_entry_id.clone())?;
    if canonical.canonical_id_str() != id {
        return Err(Error::Conflict("archive reference identity"));
    }
    Ok(NamespaceFile {
        generation,
        file_entry_id,
    })
}
