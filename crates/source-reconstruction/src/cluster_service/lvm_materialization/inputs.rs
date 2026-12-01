use domain::DataSource;
use evidence_access::lvm::{LvmPlanError, LvmVolumePlan};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, linux_import_set_repo::LinuxImportSetRepo,
    source_revision_repo::SourceRevisionRepo,
};

pub(super) fn validate_registered(
    conn: &rusqlite::Connection,
    case_id: &domain::CaseId,
    plan: &LvmVolumePlan,
    inputs: &[domain::structure::SourceRevisionRef],
) -> Result<(), LvmPlanError> {
    let mut expected = std::collections::BTreeMap::new();
    for source in &plan.sources {
        let key = (
            std::path::Path::new(&source.source_path).canonicalize()?,
            source.source_kind.to_string(),
        );
        if let Some(previous) = expected.insert(key, source) {
            if previous.content != source.content {
                return Err(LvmPlanError::InvalidContentIdentity);
            }
        }
    }
    if inputs.len() != expected.len() {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let revisions = SourceRevisionRepo::new(conn);
    let sources = DataSourceRepo::new(conn);
    let mut seen = std::collections::HashSet::new();
    for input in inputs {
        if input.case_id != case_id.0 || !seen.insert(input.source_id.as_str()) {
            return Err(LvmPlanError::InvalidContentIdentity);
        }
        let source_id = domain::DataSourceId(input.source_id.clone());
        let kind = sources.source_kind(&source_id)?;
        let source_path = sources.source_path(&source_id)?;
        let key = (
            std::path::Path::new(&source_path).canonicalize()?,
            kind.to_string(),
        );
        let source = expected
            .remove(&key)
            .ok_or(LvmPlanError::InvalidContentIdentity)?;
        revisions.require_current(input)?;
        let (current, known) = revisions.current(&case_id.0, &input.source_id)?;
        if current != *input || known.logical_size != source.content.logical_size {
            return Err(LvmPlanError::InvalidContentIdentity);
        }
        if matches!(
            kind,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        ) {
            if known.metadata_identity.as_deref()
                != Some(source.content.metadata_identity().as_str())
            {
                return Err(LvmPlanError::InvalidContentIdentity);
            }
        } else {
            let version =
                persistence_sqlite::repositories::storage_object_repo::StorageObjectRepo::new(conn)
                    .version_for_source(&case_id.0, &input.source_id)?
                    .ok_or(LvmPlanError::InvalidContentIdentity)?;
            if !matches!(
                kind,
                domain::DataSourceKind::MdRaid | domain::DataSourceKind::LvmLogicalVolume
            ) || known.metadata_identity.as_deref() != Some(version.id.0.as_str())
            {
                return Err(LvmPlanError::InvalidContentIdentity);
            }
        }
    }
    Ok(())
}

pub(super) fn from_collection(
    conn: &rusqlite::Connection,
    case_id: &domain::CaseId,
    import: &super::super::LinuxEvidenceSetImportPlan,
    plan: &LvmVolumePlan,
) -> Result<Vec<domain::structure::SourceRevisionRef>, LvmPlanError> {
    let members = LinuxImportSetRepo::new(conn);
    let revisions = SourceRevisionRepo::new(conn);
    let registered = members.find_members(&import.import_set_id)?;
    let coordinates = import
        .members
        .iter()
        .map(|member| Ok((member, member.source_path.canonicalize()?)))
        .collect::<Result<Vec<_>, LvmPlanError>>()?;
    let mut inputs = Vec::with_capacity(plan.sources.len());
    let mut selected = std::collections::HashSet::new();
    for source in &plan.sources {
        let canonical = std::path::Path::new(&source.source_path).canonicalize()?;
        let mut matched = coordinates.iter().filter(|(member, path)| {
            member.source_kind == source.source_kind && path == &canonical
        });
        let (member, _) = matched.next().ok_or(LvmPlanError::InvalidContentIdentity)?;
        if matched.next().is_some() {
            return Err(LvmPlanError::InvalidContentIdentity);
        }
        let persisted = registered
            .iter()
            .find(|record| record.member_index == member.member_index)
            .ok_or(LvmPlanError::InvalidContentIdentity)?;
        if std::path::Path::new(&persisted.source_path) != member.source_path
            || persisted.source_kind != member.source_kind.to_string()
        {
            return Err(LvmPlanError::InvalidContentIdentity);
        }
        let source_id = members
            .find_member_source_id(&case_id.0, &import.import_set_id, member.member_index)?
            .ok_or(LvmPlanError::InvalidContentIdentity)?;
        if selected.insert(source_id.clone()) {
            inputs.push(revisions.current(&case_id.0, &source_id)?.0);
        }
    }
    Ok(inputs)
}

pub(super) fn validate(
    conn: &rusqlite::Connection,
    source: &DataSource,
) -> Result<(), LvmPlanError> {
    let case_id = DataSourceRepo::new(conn).case_id(&source.id)?;
    SourceRevisionRepo::new(conn).require_current_inputs(&case_id.0, &source.id.0)?;
    Ok(())
}
