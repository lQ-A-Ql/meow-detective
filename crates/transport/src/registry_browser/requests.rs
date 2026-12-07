use crate::{proto::meow::registry::browser::v1 as wire, CommandError};
use domain::registry_browser as model;

fn invalid(message: &'static str) -> CommandError {
    CommandError::invalid_input(message)
}

fn case_id(value: &str) -> Result<(), CommandError> {
    if value.trim().is_empty() || value.len() > 256 {
        return Err(invalid("caseId is required"));
    }
    Ok(())
}

fn session(value: &str) -> Result<(), CommandError> {
    if value.trim().is_empty() || value.len() > 256 {
        return Err(invalid("sessionId is required"));
    }
    Ok(())
}

fn cursor(value: &Option<String>) -> Result<(), CommandError> {
    if value
        .as_ref()
        .is_some_and(|value| value.is_empty() || value.len() > 4096)
    {
        return Err(invalid("cursor is invalid"));
    }
    Ok(())
}

pub fn list_hives(
    value: wire::ListHivesRequest,
) -> Result<(String, model::RegistryHiveListRequest), CommandError> {
    case_id(&value.case_id)?;
    let source = value.source.ok_or_else(|| invalid("source is required"))?;
    if source.case_id != value.case_id || source.source_id.trim().is_empty() || source.revision == 0
    {
        return Err(invalid("source revision is invalid"));
    }
    if !(1..=200).contains(&value.limit) {
        return Err(invalid("limit must be between 1 and 200"));
    }
    cursor(&value.cursor)?;
    Ok((
        value.case_id,
        model::RegistryHiveListRequest {
            source: domain::structure::SourceRevisionRef {
                case_id: source.case_id,
                source_id: source.source_id,
                revision: source.revision,
            },
            limit: value.limit,
            cursor: value.cursor,
        },
    ))
}

pub fn open_hive(
    value: wire::OpenHiveRequest,
) -> Result<(String, model::RegistryHiveOpenRequest), CommandError> {
    case_id(&value.case_id)?;
    let reference = value
        .file_ref
        .as_ref()
        .ok_or_else(|| invalid("fileRef is required"))?;
    let reference = crate::evidence_reference::from_proto(reference)
        .map_err(|_| invalid("fileRef is invalid"))?;
    if reference.case_id() != value.case_id
        || reference.kind() != domain::evidence_lineage::EvidenceKind::File
    {
        return Err(invalid("fileRef must identify a file in the request case"));
    }
    let view = match wire::HiveView::try_from(value.view) {
        Ok(wire::HiveView::Base) => model::RegistryHiveView::Base,
        Ok(wire::HiveView::Recovered) => model::RegistryHiveView::Recovered,
        _ => return Err(invalid("hive view is invalid")),
    };
    Ok((
        value.case_id,
        model::RegistryHiveOpenRequest {
            file_ref: reference,
            view,
        },
    ))
}

pub fn resolve_key(
    value: wire::ResolveKeyRequest,
) -> Result<(String, model::RegistryKeyResolveRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    if value.key_path.len() > 4096 {
        return Err(invalid("keyPath is invalid"));
    }
    Ok((
        value.case_id,
        model::RegistryKeyResolveRequest {
            session_id: value.session_id,
            key_path: value.key_path,
        },
    ))
}

pub fn subkeys(
    value: wire::ListSubkeysRequest,
) -> Result<(String, model::RegistrySubkeysRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    if value.key_id.trim().is_empty() || !(1..=200).contains(&value.limit) {
        return Err(invalid("keyId and limit are required"));
    }
    cursor(&value.cursor)?;
    Ok((
        value.case_id,
        model::RegistrySubkeysRequest {
            session_id: value.session_id,
            key_id: value.key_id,
            limit: value.limit,
            cursor: value.cursor,
        },
    ))
}

pub fn values(
    value: wire::ListValuesRequest,
) -> Result<(String, model::RegistryValuesRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    if value.key_id.trim().is_empty() || !(1..=200).contains(&value.limit) {
        return Err(invalid("keyId and limit are required"));
    }
    cursor(&value.cursor)?;
    Ok((
        value.case_id,
        model::RegistryValuesRequest {
            session_id: value.session_id,
            key_id: value.key_id,
            limit: value.limit,
            cursor: value.cursor,
        },
    ))
}

pub fn range(
    value: wire::ReadValueRangeRequest,
) -> Result<(String, model::RegistryValueRangeRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    if value.key_id.trim().is_empty()
        || value.value_id.trim().is_empty()
        || !(1..=65_536).contains(&value.length)
    {
        return Err(invalid("value range input is invalid"));
    }
    Ok((
        value.case_id,
        model::RegistryValueRangeRequest {
            session_id: value.session_id,
            key_id: value.key_id,
            value_id: value.value_id,
            offset: value.offset,
            length: value.length,
        },
    ))
}

pub fn close(
    value: wire::CloseHiveRequest,
) -> Result<(String, model::RegistryHiveCloseRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    Ok((
        value.case_id,
        model::RegistryHiveCloseRequest {
            session_id: value.session_id,
        },
    ))
}

pub fn search(
    value: wire::SearchHiveRequest,
) -> Result<(String, model::RegistrySearchRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    if value.query.len() > 256 {
        return Err(invalid("query is invalid"));
    }
    Ok((
        value.case_id,
        model::RegistrySearchRequest {
            session_id: value.session_id,
            query: value.query,
        },
    ))
}

pub fn locate(
    value: wire::LocateSearchHitRequest,
) -> Result<(String, model::RegistrySearchLocateRequest), CommandError> {
    case_id(&value.case_id)?;
    session(&value.session_id)?;
    if value.key_path.len() > 4096 {
        return Err(invalid("keyPath is invalid"));
    }
    Ok((
        value.case_id,
        model::RegistrySearchLocateRequest {
            session_id: value.session_id,
            key_path: value.key_path,
            key_cell_offset: value.key_cell_offset,
            value_cell_offset: value.value_cell_offset,
            value_index: value.value_index,
        },
    ))
}
