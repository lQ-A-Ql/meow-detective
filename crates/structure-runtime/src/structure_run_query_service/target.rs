use super::{Result, StructureRunQueryError as Error};
use domain::{
    structure::{RunOwner, TargetResult},
    structure_query::StructureTarget,
};
use persistence_sqlite::CaseReadAccess;

pub(super) fn project(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    high_water: u64,
    result: TargetResult,
) -> Result<StructureTarget> {
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    let lineage = super::target_lineage::subjects(connection, owner, high_water, &result)?;
    Ok(StructureTarget {
        result,
        lineage_subjects: lineage.targets,
        source_lineage_subjects: lineage.sources,
    })
}
