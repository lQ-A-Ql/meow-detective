use domain::DataSource;
use evidence_access::storage_pools::LvmPlanError;
use evidence_access::storage_pools::LvmVolumePlan;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

pub(super) fn validate_registered(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
        source.content.validate_revision(conn, input)?;
    }
    Ok(())
}

pub(super) fn validate(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &DataSource,
) -> Result<(), LvmPlanError> {
    let case_id = DataSourceRepo::new(conn).case_id(&source.id)?;
    SourceRevisionRepo::new(conn).require_current_inputs(&case_id.0, &source.id.0)?;
    Ok(())
}
