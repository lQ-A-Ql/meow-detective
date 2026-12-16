use std::collections::BTreeSet;

use domain::structure::SourceCaptureRef;
use persistence_sqlite::repositories::{
    linux_import_set_repo::LinuxImportSetRepo, source_revision_repo::SourceRevisionRepo,
};

use super::{super::RuntimeError, NativeInputBinding};

pub(super) fn role(import_set_id: &Option<String>) -> Result<String, RuntimeError> {
    Ok(domain::structure::canonical_identity(
        "native-collection-scope-v1",
        import_set_id,
    )?)
}

pub(in crate::structure_runtime) fn import_set(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    capture: &SourceCaptureRef,
) -> Result<Option<String>, RuntimeError> {
    let revisions = SourceRevisionRepo::new(connection);
    let members = LinuxImportSetRepo::new(connection);
    let mut sets = BTreeSet::new();
    for reference in revisions
        .dependency_revisions(&capture.source)
        .map_err(super::super::native_catalog::catalog_database_error)?
    {
        match members.find_member_by_source(&reference.source_id)? {
            Some(member) => {
                if members.find_member_source_id(
                    &capture.source.case_id,
                    &member.import_set_id,
                    member.member_index,
                )? != Some(reference.source_id)
                {
                    return Err(RuntimeError::InvalidDefinition);
                }
                sets.insert(Some(member.import_set_id));
            }
            None if revisions
                .inputs(&reference.case_id, &reference.source_id)?
                .is_empty() =>
            {
                sets.insert(None);
            }
            None => {}
        }
    }
    if sets.len() != 1 {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(sets.pop_first().expect("one validated collection scope"))
}

pub(in crate::structure_runtime) fn require_same(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    inputs: &[NativeInputBinding],
) -> Result<(), RuntimeError> {
    let first = inputs.first().ok_or(RuntimeError::InvalidDefinition)?;
    let expected = import_set(connection, &first.capture)?;
    for input in &inputs[1..] {
        if input.capture.source.case_id != first.capture.source.case_id
            || import_set(connection, &input.capture)? != expected
        {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    Ok(())
}
