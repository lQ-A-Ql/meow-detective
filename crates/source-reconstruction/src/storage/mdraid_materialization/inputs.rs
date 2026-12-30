use domain::{CaseId, DataSource};
use evidence_access::storage_pools::MdRaidArrayPlan;
use evidence_access::storage_pools::MdRaidPlanError;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

pub(super) fn validate_registered(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
    plan: &MdRaidArrayPlan,
    inputs: &[domain::structure::SourceRevisionRef],
) -> Result<(), MdRaidPlanError> {
    if inputs.len() != plan.source_content.len() {
        return Err(MdRaidPlanError::InvalidContentIdentity);
    }
    let revisions = SourceRevisionRepo::new(conn);
    let sources = DataSourceRepo::new(conn);
    let mut seen = std::collections::HashSet::new();
    for (content, input) in plan.source_content.iter().zip(inputs) {
        if input.case_id != case_id.0 || !seen.insert(input.source_id.as_str()) {
            return Err(MdRaidPlanError::InvalidContentIdentity);
        }
        if sources.source_kind(&domain::DataSourceId(input.source_id.clone()))?
            != *content.source_kind()
        {
            return Err(MdRaidPlanError::InvalidContentIdentity);
        }
        let source_path = sources.source_path(&domain::DataSourceId(input.source_id.clone()))?;
        if std::path::Path::new(&source_path).canonicalize()?
            != std::path::Path::new(content.source_path())
        {
            return Err(MdRaidPlanError::InvalidContentIdentity);
        }
        revisions.require_current(input)?;
        content.validate_revision(conn, input)?;
    }
    Ok(())
}

pub(super) fn validate(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &DataSource,
) -> Result<(), MdRaidPlanError> {
    let case_id = DataSourceRepo::new(conn).case_id(&source.id)?;
    SourceRevisionRepo::new(conn).require_current_inputs(&case_id.0, &source.id.0)?;
    Ok(())
}
