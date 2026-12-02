use super::{invalid, primitives, validation, DtoResult, MAX_STRUCTURE_RUN_PAGE_BYTES};
use crate::dto::structure_run::coverage_summary::{
    StructureCoverageSelectorDto as Selector, StructureRuntimeScopeDto, StructureTargetKeyRangeDto,
};

pub(super) fn validate(value: &Selector) -> DtoResult {
    match value {
        Selector::Block { range, view_id } => {
            primitives::text(view_id)?;
            primitives::byte_range(range)?;
        }
        Selector::File {
            view_id,
            namespace_snapshot,
            file_entry_id,
            range,
            ..
        } => {
            primitives::text(view_id)?;
            primitives::text(namespace_snapshot)?;
            primitives::text(file_entry_id)?;
            if let Some(range) = range {
                primitives::byte_range(range)?;
            }
        }
        Selector::Object {
            view_id,
            object_id,
            object_version,
            range,
            ..
        } => {
            primitives::text(view_id)?;
            primitives::text(object_id)?;
            primitives::text(object_version)?;
            if let Some(range) = range {
                primitives::byte_range(range)?;
            }
        }
        Selector::Key {
            view_id,
            boundary,
            range,
            ..
        } => {
            primitives::text(view_id)?;
            primitives::version(boundary)?;
            key_range(range)?;
        }
        Selector::Namespace {
            view_id,
            namespace_snapshot,
            root_id,
            query_json,
        } => {
            primitives::text(view_id)?;
            primitives::text(namespace_snapshot)?;
            primitives::text(root_id)?;
            validation::json_object(
                query_json,
                "queryJson",
                MAX_STRUCTURE_RUN_PAGE_BYTES as usize,
            )?;
        }
        value @ Selector::Event { .. } => event(value)?,
        Selector::Runtime {
            view_id,
            snapshot_id,
            state_kind,
            scope,
        } => {
            primitives::text(view_id)?;
            primitives::text(snapshot_id)?;
            primitives::text(state_kind)?;
            runtime(scope)?;
        }
    }
    Ok(())
}

fn event(value: &Selector) -> DtoResult {
    let Selector::Event {
        view_id,
        sequence_domain,
        boundary,
        first,
        last_inclusive,
        time_json,
        ordering,
    } = value
    else {
        return Err(invalid());
    };
    primitives::text(view_id)?;
    primitives::text(sequence_domain)?;
    primitives::version(boundary)?;
    if let Some(first) = first {
        primitives::decimal(first)?;
    }
    if let Some(last) = last_inclusive {
        primitives::decimal(last)?;
    }
    if let (Some(first), Some(last)) = (first, last_inclusive) {
        if primitives::decimal(first)? > primitives::decimal(last)? {
            return Err(invalid());
        }
    }
    if let Some(time) = time_json {
        validation::json_object(time, "timeJson", MAX_STRUCTURE_RUN_PAGE_BYTES as usize)?;
    }
    if !matches!(
        ordering.as_str(),
        "native_sequence" | "event_time" | "observation_time" | "reception_time"
    ) {
        return Err(invalid());
    }
    Ok(())
}

fn runtime(scope: &StructureRuntimeScopeDto) -> DtoResult {
    match scope {
        StructureRuntimeScopeDto::Process { process_id } => {
            primitives::decimal(process_id)?;
        }
        StructureRuntimeScopeDto::Region {
            process_id,
            region_id,
            range,
        } => {
            primitives::text(region_id)?;
            if let Some(id) = process_id {
                primitives::decimal(id)?;
            }
            if let Some(range) = range {
                primitives::byte_range(range)?;
            }
        }
        StructureRuntimeScopeDto::Snapshot => {}
    }
    Ok(())
}

fn key_range(value: &StructureTargetKeyRangeDto) -> DtoResult {
    match value {
        StructureTargetKeyRangeDto::All => {}
        StructureTargetKeyRangeDto::Exact { key_hex } => primitives::hex(key_hex)?,
        StructureTargetKeyRangeDto::Interval {
            lower_key_hex,
            lower_inclusive,
            upper_key_hex,
            upper_inclusive,
            ordering,
            comparator_id,
        } => {
            if lower_key_hex.is_some() != lower_inclusive.is_some()
                || upper_key_hex.is_some() != upper_inclusive.is_some()
            {
                return Err(invalid());
            }
            for key in [lower_key_hex, upper_key_hex].into_iter().flatten() {
                primitives::hex(key)?;
            }
            match (ordering.as_str(), comparator_id) {
                ("bytewise", None) => {}
                ("native", Some(id)) => primitives::text(id)?,
                _ => return Err(invalid()),
            }
        }
    }
    Ok(())
}
