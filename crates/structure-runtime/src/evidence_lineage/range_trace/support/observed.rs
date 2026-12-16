use std::collections::{BTreeMap, BTreeSet};

use domain::{
    evidence_lineage::{EvidenceRef, EvidenceScope, SupportGroup, SupportMember, SupportSemantics},
    structure::{ByteRangeSet, NativeReadObservation, ReadOperation, VerificationReceipt},
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::super::super::{LineagePublicationError, LineagePublicationResult};

pub(super) fn groups(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    receipt: &VerificationReceipt,
    attempt: &domain::structure::NativeReadTraceAttempt,
    operation: &ReadOperation,
) -> LineagePublicationResult<Vec<SupportGroup>> {
    let mapping = operation
        .mapping()
        .ok_or(LineagePublicationError::Binding)?;
    let mut members = vec![SupportMember::new(
        EvidenceRef::object_version(
            &receipt.source_revision.case_id,
            mapping.object_version.clone(),
        )?,
        "native-mapping",
        EvidenceScope::subject(),
        None,
    )?];
    let mut sizes = BTreeMap::new();
    let mut observed = BTreeSet::new();
    for read in attempt
        .native_reads
        .as_ref()
        .ok_or(LineagePublicationError::Binding)?
    {
        let NativeReadObservation::Device {
            source,
            range,
            bytes_read,
            error_kind,
            ..
        } = read
        else {
            continue;
        };
        if error_kind.is_some() || *bytes_read == 0 {
            continue;
        }
        if *bytes_read != range.length() {
            return Err(LineagePublicationError::Binding);
        }
        if !observed.insert((source.source_id.clone(), range.start(), range.length())) {
            continue;
        }
        let size = if let Some(size) = sizes.get(&source.source_id) {
            *size
        } else {
            let size = SourceRevisionRepo::new(connection)
                .find_revision(source)?
                .ok_or(LineagePublicationError::Binding)?
                .logical_size;
            sizes.insert(source.source_id.clone(), size);
            size
        };
        members.push(SupportMember::new(
            EvidenceRef::source_revision(source.clone())?,
            "native-device",
            EvidenceScope::bytes(
                ByteRangeSet::new(size, [*range]).map_err(|_| LineagePublicationError::Binding)?,
            )?,
            None,
        )?);
    }
    Ok(vec![SupportGroup::new(
        super::members::buffer_scope(attempt.range.length())?,
        SupportSemantics::AllRequired,
        members,
    )?])
}
