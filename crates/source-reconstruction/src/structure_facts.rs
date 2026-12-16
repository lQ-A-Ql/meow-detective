use domain::{structure::StructureGraph, CaseId};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;

mod backend;
mod collect;
mod error;
mod host;
mod journal;
mod kubernetes;
mod model;
mod pve;
pub use error::StructureFactError;

pub fn get_structure_fact_graph(
    session: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    source_ids: &[String],
) -> Result<StructureGraph, StructureFactError> {
    session.read().with_read_snapshot(|snapshot| {
        let mut projection = model::FactProjection::default();
        let sources = DataSourceRepo::new(snapshot).find_by_case(case_id)?;
        for requested in source_ids {
            if !sources.iter().any(|source| source.id.0 == *requested) {
                return Err(StructureFactError::MissingSource(requested.clone()));
            }
        }
        for source in sources {
            if !source_ids.is_empty() && !source_ids.contains(&source.id.0) {
                continue;
            }
            let storage = DataSourceRepo::new(snapshot).find_storage(&source.id)?;
            let Some(storage) = storage.filter(|storage| {
                storage.platform == "linux"
                    && matches!(storage.import_state.as_str(), "ready" | "ready_metadata")
            }) else {
                continue;
            };
            collect::collect_source(
                snapshot,
                case_root,
                case_id,
                &source,
                &storage.import_state,
                &mut projection,
            )?;
        }
        projection.finish()
    })
}

#[cfg(test)]
#[path = "../tests/unit/structure_facts.rs"]
mod tests;
