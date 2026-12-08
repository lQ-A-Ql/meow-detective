use domain::{evidence_task::CarvedArtifact, structure::SourceRevisionRef};
use domain::{CaseId, DataSourceId, DataSourceKind};
use evidence_core::SharedReaderFactory;
use persistence_source::repositories::artifact_repo::ArtifactRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;
use std::path::Path;
use transport::CommandError;

pub(crate) fn source_revision(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    source: &str,
) -> Result<String, CommandError> {
    source_revision_for(
        conn,
        root,
        case,
        source,
        evidence_core::carving::PNG_VALIDATOR_VERSION,
    )
}
pub(crate) fn source_revision_for(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    source: &str,
    validator: &str,
) -> Result<String, CommandError> {
    let source_meta = DataSourceRepo::new(conn)
        .find_by_case(case)
        .map_err(CommandError::from_service_error)?
        .into_iter()
        .find(|entry| entry.id.0 == source)
        .ok_or_else(|| CommandError::not_found("Carving source"))?;
    if !matches!(source_meta.kind, DataSourceKind::Raw | DataSourceKind::E01) {
        return Err(CommandError::invalid_input(
            "Carving requires a RAW/E01 logical disk view",
        ));
    }
    let target = evidence_access::digest_service::DigestTarget {
        data_source_id: Some(source),
        file_id: None,
        partition_index: None,
    };
    let identity = evidence_access::digest_service::identity::snapshot(conn, root, case, &target)
        .map_err(CommandError::from_typed_service_error)?;
    Ok(format!("{}:{}", validator, identity.revision))
}
pub(super) fn factory(
    conn: &Connection,
    case: &CaseId,
    source: &str,
) -> Result<SharedReaderFactory, CommandError> {
    let source = DataSourceRepo::new(conn)
        .find_by_case(case)
        .map_err(CommandError::from_service_error)?
        .into_iter()
        .find(|s| s.id.0 == source)
        .ok_or_else(|| CommandError::not_found("Carving source"))?;
    let storage = DataSourceRepo::new(conn)
        .find_storage(&source.id)
        .map_err(CommandError::from_service_error)?;
    if storage.is_none_or(|s| s.import_state != "ready") {
        return Err(CommandError::conflict("Carving source is not ready"));
    }
    if !matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01) {
        return Err(CommandError::invalid_input(
            "Carving requires a RAW/E01 logical disk view",
        ));
    }
    evidence_access::source_runtime::open_factory(&source.source_path, &source.kind)
        .map_err(|_| CommandError::internal("Cannot open carving evidence view"))
}
pub(crate) struct CarvingRange<'a> {
    pub source_id: &'a str,
    pub offset: Option<u64>,
    pub length: Option<u64>,
}

pub(super) fn prepare(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    request: CarvingRange<'_>,
    validator: &str,
) -> Result<(SharedReaderFactory, evidence_core::carving::CarveScope), CommandError> {
    if request
        .length
        .is_some_and(|length| !(1..=1024 * 1024 * 1024).contains(&length))
    {
        return Err(CommandError::invalid_input(
            "Carving range exceeds task budget",
        ));
    }
    let revision = source_revision_for(conn, root, case, request.source_id, validator)?;
    let factory = factory(conn, case, request.source_id)?;
    let offset = request.offset.unwrap_or(0);
    let remaining = factory
        .logical_size()
        .checked_sub(offset)
        .ok_or_else(|| CommandError::invalid_input("Carving offset outside source"))?;
    let length = request.length.unwrap_or(remaining.min(64 * 1024 * 1024));
    let scope = evidence_core::carving::CarveScope {
        source_id: request.source_id.to_owned(),
        revision,
        view: "logicalDisk".into(),
        source_length: factory.logical_size(),
        offset,
        length,
    };
    scope.end().map_err(super::run::core_error)?;
    Ok((factory, scope))
}
pub(super) fn from_artifact(
    artifact: &domain::Artifact,
    source: &DataSourceId,
    reference: &SourceRevisionRef,
) -> Result<CarvedArtifact, CommandError> {
    let value = |key: &str| {
        artifact
            .attrs
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| CommandError::security("Carving provenance is incomplete"))
    };
    if !matches!(artifact.family.as_str(), "carving.png" | "carving.zip")
        || artifact.extractor_id.as_deref() != Some(artifact.family.as_str())
        || value("dataSourceId")? != source.0
    {
        return Err(CommandError::security("Carving artifact source mismatch"));
    }
    let expected_validator = if artifact.family == "carving.zip" {
        evidence_core::carving::ZIP_VALIDATOR_VERSION
    } else {
        evidence_core::carving::PNG_VALIDATOR_VERSION
    };
    if value("validatorVersion")? != expected_validator {
        return Err(CommandError::security("Carving validator version mismatch"));
    }
    let stored_revision: SourceRevisionRef = serde_json::from_value(
        artifact
            .attrs
            .get("sourceRevision")
            .cloned()
            .ok_or_else(|| CommandError::security("Carving source revision is missing"))?,
    )
    .map_err(|_| CommandError::security("Carving source revision is invalid"))?;
    if stored_revision != *reference {
        return Err(CommandError::security("Carving source revision changed"));
    }
    Ok(CarvedArtifact {
        artifact_id: source_kernel::source_db::encode_source_scoped_id(source, &artifact.id.0),
        source_revision: stored_revision,
        input_fingerprint: value("inputFingerprint")?,
        view: value("view")?,
        offset: artifact
            .attrs
            .get("offset")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| CommandError::security("Carving byte address is invalid"))?,
        length: artifact
            .attrs
            .get("length")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| CommandError::security("Carving byte length is invalid"))?,
        sha256: value("sha256")?,
        validator_version: value("validatorVersion")?,
    })
}
pub(super) fn load(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    id: &str,
) -> Result<CarvedArtifact, CommandError> {
    let (source, local) = source_kernel::source_db::parse_source_scoped_id("Carved artifact", id)
        .map_err(CommandError::from_service_error)?;
    let source_db =
        source_kernel::source_db::open_ready_source_read_only_by_id(conn, root, case, &source)
            .map_err(CommandError::from_service_error)?;
    let artifact = ArtifactRepo::new(&source_db.connection)
        .find_by_id(&local)
        .map_err(CommandError::from_service_error)?
        .ok_or_else(|| CommandError::not_found("Carved artifact"))?;
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
            .current(&case.0, &source.0)
            .map_err(CommandError::from_service_error)?
            .0;
    let result = from_artifact(&artifact, &source, &reference)?;
    if result.view != "logicalDisk"
        || result.input_fingerprint
            != source_revision_for(conn, root, case, &source.0, &result.validator_version)?
    {
        return Err(CommandError::security("Carving source revision changed"));
    }
    Ok(result)
}
