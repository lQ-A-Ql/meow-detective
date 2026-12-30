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
) -> Result<Vec<(String, String)>, LvmPlanError> {
    let mut expected = std::collections::BTreeMap::new();
    for source in &plan.sources {
        let key = (
            std::path::Path::new(&source.source_path).canonicalize()?,
            source.source_kind.to_string(),
        );
        let (content, pvs) = expected
            .entry(key)
            .or_insert_with(|| (&source.content, Vec::new()));
        if *content != &source.content {
            return Err(LvmPlanError::InvalidContentIdentity);
        }
        pvs.push(&source.pv_uuid);
    }
    if inputs.len() != expected.len() {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let sources = DataSourceRepo::new(conn);
    let mut seen = std::collections::HashSet::new();
    let mut physical = Vec::new();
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
        let (content, pvs) = expected
            .remove(&key)
            .ok_or(LvmPlanError::InvalidContentIdentity)?;
        content.validate_revision(conn, input)?;
        for uuid in pvs {
            physical.push((input.source_id.clone(), uuid.clone()));
        }
    }
    Ok(physical)
}

pub(super) fn validate(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &DataSource,
) -> Result<(), LvmPlanError> {
    let case_id = DataSourceRepo::new(conn).case_id(&source.id)?;
    SourceRevisionRepo::new(conn).require_current_inputs(&case_id.0, &source.id.0)?;
    Ok(())
}
