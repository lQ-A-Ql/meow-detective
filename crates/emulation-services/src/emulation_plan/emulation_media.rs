use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use super::EmulationPlanError;
use domain::{structure::SourceRevisionRef, CaseId, DataSource, DataSourceId, DataSourceKind};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use rusqlite::Connection;

pub const MAX_EMULATION_MEDIA: usize = 15;

pub struct EmulationMediaPlan {
    pub selected: DataSource,
    pub media: Vec<EmulationMedium>,
    pub dependencies: Vec<SourceRevisionRef>,
}

pub struct EmulationMedium {
    pub(super) source: DataSource,
    pub(super) scope: source_kernel::source_runtime::read_scope::SourceReadScope,
}

pub fn plan_emulation_media(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
) -> Result<EmulationMediaPlan, EmulationPlanError> {
    let transaction = conn
        .unchecked_transaction()
        .map_err(persistence_sqlite::DbError::from)?;
    let selected = DataSourceRepo::new(&transaction)
        .find_by_id(case, source)?
        .ok_or_else(|| EmulationPlanError::NotFound(source.0.clone()))?;
    let reference = SourceRevisionRepo::new(&transaction)
        .current(&case.0, &source.0)?
        .0;
    let plan = resolve_media(&transaction, root, case, selected, reference)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    for medium in &plan.media {
        medium.scope.validate_full()?;
    }
    Ok(plan)
}

pub(super) fn resolve_media(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    selected: DataSource,
    reference: SourceRevisionRef,
) -> Result<EmulationMediaPlan, EmulationPlanError> {
    let repo = DataSourceRepo::new(conn);
    let sources = repo
        .find_by_case(case)?
        .into_iter()
        .map(|source| (source.id.0.clone(), source))
        .collect::<BTreeMap<_, _>>();
    let revisions = SourceRevisionRepo::new(conn);
    let dependencies = revisions.dependency_revisions(&reference)?;
    let mut pending = vec![reference];
    let mut visited = BTreeSet::new();
    let mut media = BTreeMap::new();
    while let Some(reference) = pending.pop() {
        if !visited.insert(reference.source_id.clone()) {
            continue;
        }
        let item = sources
            .get(&reference.source_id)
            .ok_or_else(|| EmulationPlanError::NotFound(reference.source_id.clone()))?;
        if !matches!(
            repo.find_storage(&item.id)?
                .map(|storage| storage.import_state)
                .as_deref(),
            Some("ready" | "ready_metadata")
        ) {
            return Err(EmulationPlanError::SourceNotReady(item.id.0.clone()));
        }
        if matches!(
            item.kind,
            DataSourceKind::LvmLogicalVolume | DataSourceKind::BtrfsPool
        ) {
            let parents = revisions.inputs(&case.0, &item.id.0)?;
            if parents.is_empty() {
                return Err(EmulationPlanError::SourceNotReady(
                    "derived source has no parent media".into(),
                ));
            }
            pending.extend(parents);
        } else if matches!(
            item.kind,
            DataSourceKind::E01
                | DataSourceKind::Raw
                | DataSourceKind::MdRaid
                | DataSourceKind::CephRbd
                | DataSourceKind::NestedRange
        ) {
            let scope = media_source_scope(conn, root, &reference)?;
            media.insert(
                item.id.0.clone(),
                EmulationMedium {
                    source: item.clone(),
                    scope,
                },
            );
        } else {
            return Err(EmulationPlanError::Unsupported(
                "source does not provide block media".into(),
            ));
        }
        if media.len() > MAX_EMULATION_MEDIA {
            return Err(EmulationPlanError::Unsupported(
                "emulation media count exceeds 15".into(),
            ));
        }
    }
    Ok(EmulationMediaPlan {
        selected,
        media: media.into_values().collect(),
        dependencies,
    })
}

pub fn media_source_scope(
    conn: &Connection,
    root: &Path,
    reference: &SourceRevisionRef,
) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, EmulationPlanError> {
    Ok(evidence_access::source_runtime::media::media_source_scope(
        conn, root, reference,
    )?)
}
