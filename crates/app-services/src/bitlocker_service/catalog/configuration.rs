use std::{collections::BTreeMap, sync::Arc};

use domain::structure::{canonical_identity, CapabilityKind, StructureRequest};
use import_core::catalog::BitLockerCatalogSelection;
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::unlocked_catalog_error as catalog_error;
use structure_runtime::structure_runtime::CapabilityEntry;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::RuntimeError;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_ROLE;

use super::{access::BitLockerReaderPort, operation::BitLockerCatalogOperation};

pub(crate) fn configure(
    readers: &BitLockerReaderPort,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    request: &StructureRequest,
    registry: &mut ExecutableRegistry,
    seeds: &mut Vec<CapabilityEntry>,
) -> Result<(), RuntimeError> {
    let selections = selections(request)?;
    if selections.is_empty() {
        return Ok(());
    }
    let scope = source_scope_id(request)?;
    for selection in selections.values() {
        let capture = &selection.capture;
        let kind = persistence_sqlite::repositories::DataSourceRepo::new(connection)
            .source_kind(&domain::DataSourceId(capture.source.source_id.clone()))?;
        super::super::source::validate_source_kind(&kind).map_err(|_| {
            RuntimeError::Target(domain::structure::TargetFailure::UnsupportedFeature {
                capability: CapabilityKind::Namespace,
            })
        })?;
        let registered = canonical_identity("registered-source-view-v1", capture)?;
        let native = canonical_identity("native-source-view-v1", capture)?;
        seeds.retain(|seed| {
            seed.capability.view_id != registered && seed.capability.view_id != native
        });
        let mut seed = published_source_seed(connection, capture, &scope)?;
        seed.native_roles = std::collections::BTreeSet::from([UNLOCKED_CATALOG_ROLE.into()]);
        seeds.push(seed);
    }
    register(registry, selections, readers.clone())
}

pub(crate) fn register(
    registry: &mut ExecutableRegistry,
    selections: BTreeMap<String, BitLockerCatalogSelection>,
    readers: BitLockerReaderPort,
) -> Result<(), RuntimeError> {
    let selections = Arc::new(selections);
    for kind in [CapabilityKind::AcquiredBytes, CapabilityKind::BlockRange] {
        registry.register(Box::new(BitLockerCatalogOperation {
            selections: Arc::clone(&selections),
            readers: readers.clone(),
            kind,
        }))?;
    }
    Ok(())
}

fn selections(
    request: &StructureRequest,
) -> Result<BTreeMap<String, BitLockerCatalogSelection>, RuntimeError> {
    let mut selections = BTreeMap::new();
    for hint in &request.adapter_hints {
        let Some(selection) =
            BitLockerCatalogSelection::from_request_hint(hint).map_err(catalog_error)?
        else {
            continue;
        };
        if !request.source_scope.contains(&selection.capture) {
            return Err(RuntimeError::InvalidDefinition);
        }
        let id = canonical_identity("source-capture-v1", &selection.capture)?;
        if selections.insert(id, selection).is_some() {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    Ok(selections)
}
