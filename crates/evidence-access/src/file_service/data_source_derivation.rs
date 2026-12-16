use std::collections::BTreeMap;

use domain::source_query::{
    DataSourceDerivation, DataSourceDerivationLocator, DataSourceDerivationParent,
    DataSourceSummary,
};
use persistence_sqlite::repositories::{
    nested_evidence_repo::NestedEvidenceRepo, source_revision_repo::SourceRevisionRepo,
};
use persistence_sqlite::CaseReadAccess;

use super::FileServiceError;

pub(crate) fn enrich_data_source_derivations(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    sources: &mut [DataSourceSummary],
) -> Result<(), FileServiceError> {
    let mut parents = BTreeMap::<String, Vec<DataSourceDerivationParent>>::new();
    for row in SourceRevisionRepo::new(conn).derivation_parents(case_id)? {
        parents
            .entry(row.derived_source_id)
            .or_default()
            .push(DataSourceDerivationParent {
                data_source_id: row.parent_source_id,
                name: row.parent_name,
                kind: row.parent_kind,
                revision: row.parent_revision,
            });
    }
    let mut locators = BTreeMap::<String, DataSourceDerivationLocator>::new();
    for row in NestedEvidenceRepo::new(conn).find_for_case(case_id)? {
        locators
            .entry(row.derived_data_source_id)
            .or_insert(DataSourceDerivationLocator {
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
        source.derivation = Some(DataSourceDerivation {
            relation_kind: source.kind.clone(),
            parents,
            locator: locators.remove(&source.id),
        });
    }
    Ok(())
}
