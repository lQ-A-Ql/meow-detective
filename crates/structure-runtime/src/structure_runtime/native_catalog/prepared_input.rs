use import_core::import_precheck::{ImportSetMemberConfig, ImportSourceConfig};

use super::super::{
    native_discovery::load_catalog_probe, ActivityDefinition, ExecutionContext, RuntimeError,
};
use super::{definition::CatalogParameters, NativeCatalogInput};

pub(super) fn config(
    input: &NativeCatalogInput,
    parameters: &CatalogParameters,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ImportSourceConfig, RuntimeError> {
    let mut config = input.import_config.clone();
    let Some(prepared) = load_catalog_probe(&parameters.input, activity, context)? else {
        if !parameters.parents.is_empty()
            || context
                .input_proofs
                .contains_key(&parameters.input.capability.id)
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        return Ok(config);
    };
    config.prepared_probe = Some(prepared.probe);
    if let Some(plan) = prepared.collection_plan {
        let index = prepared.member_index.ok_or(RuntimeError::InvalidOutput)?;
        let import_set_id = config.import_set.as_ref().map_or_else(
            || input.capture.acquisition_id.0.clone(),
            |member| member.import_set_id.clone(),
        );
        config.import_set = Some(ImportSetMemberConfig {
            import_set_id,
            member_index: index.try_into().map_err(|_| RuntimeError::Capacity)?,
            member_count: parameters
                .parents
                .len()
                .try_into()
                .map_err(|_| RuntimeError::Capacity)?,
        });
        config.collection_plan = Some(plan);
    }
    Ok(config)
}
