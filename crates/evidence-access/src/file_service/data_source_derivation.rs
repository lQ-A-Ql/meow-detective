use std::collections::BTreeMap;

use persistence_sqlite::repositories::{
    nested_evidence_repo::NestedEvidenceRepo, source_revision_repo::SourceRevisionRepo,
};
use rusqlite::Connection;
use transport::dto::{
    DataSourceDerivationDto, DataSourceDerivationLocatorDto, DataSourceDerivationParentDto,
    DataSourceSummaryDto,
};

use super::FileServiceError;

pub(crate) fn enrich_data_source_derivations(
    conn: &Connection,
    case_id: &str,
    sources: &mut [DataSourceSummaryDto],
) -> Result<(), FileServiceError> {
    let mut parents = BTreeMap::<String, Vec<DataSourceDerivationParentDto>>::new();
    for row in SourceRevisionRepo::new(conn).derivation_parents(case_id)? {
        parents
            .entry(row.derived_source_id)
            .or_default()
            .push(DataSourceDerivationParentDto {
                data_source_id: row.parent_source_id,
                name: row.parent_name,
                kind: row.parent_kind,
                revision: row.parent_revision,
            });
    }
    let mut locators = BTreeMap::<String, DataSourceDerivationLocatorDto>::new();
    for row in NestedEvidenceRepo::new(conn).find_for_case(case_id)? {
        locators
            .entry(row.derived_data_source_id)
            .or_insert(DataSourceDerivationLocatorDto {
                parent_data_source_id: row.parent_data_source_id,
                parent_file_id: row.parent_file_id,
                nested_file_path: row.nested_file_path,
                offset: row.offset,
                length: row.length,
                probe_kind: row.probe_kind,
            });
    }
    for source in sources {
        let Some(parents) = parents.remove(&source.id) else {
            continue;
        };
        source.derivation = Some(DataSourceDerivationDto {
            relation_kind: source.kind.clone(),
            parents,
            locator: locators.remove(&source.id),
        });
    }
    Ok(())
}
