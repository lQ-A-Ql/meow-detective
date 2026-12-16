use super::CarvingError;
use domain::{evidence_task::CarvedArtifact, structure::SourceRevisionRef};
use domain::{CaseId, DataSourceId, DataSourceKind};
use evidence_core::SharedReaderFactory;
use persistence_source::repositories::artifact_repo::ArtifactRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

pub(crate) fn source_revision(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &str,
) -> Result<String, CarvingError> {
    source_revision_for(
        conn,
        root,
        case,
        source,
        evidence_core::carving::PNG_VALIDATOR_VERSION,
    )
}
pub(crate) fn source_revision_for(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &str,
    validator: &str,
) -> Result<String, CarvingError> {
    let source_meta = DataSourceRepo::new(conn)
        .find_by_case(case)?
        .into_iter()
        .find(|entry| entry.id.0 == source)
        .ok_or(CarvingError::NotFound)?;
    if !matches!(source_meta.kind, DataSourceKind::Raw | DataSourceKind::E01) {
        return Err(CarvingError::InvalidInput(
            "Carving requires a RAW/E01 logical disk view",
        ));
    }
    let target = evidence_access::digest_service::DigestTarget {
        data_source_id: Some(source),
        file_id: None,
        partition_index: None,
    };
    let identity = evidence_access::digest_service::identity::snapshot(conn, root, case, &target)?;
    Ok(format!("{}:{}", validator, identity.revision))
}
pub(super) fn factory(
    conn: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
    source: &str,
) -> Result<SharedReaderFactory, CarvingError> {
    let source = DataSourceRepo::new(conn)
        .find_by_case(case)?
        .into_iter()
        .find(|s| s.id.0 == source)
        .ok_or(CarvingError::NotFound)?;
    let storage = DataSourceRepo::new(conn).find_storage(&source.id)?;
    if storage.is_none_or(|s| s.import_state != "ready") {
        return Err(CarvingError::SourceNotReady);
    }
    if !matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01) {
        return Err(CarvingError::InvalidInput(
            "Carving requires a RAW/E01 logical disk view",
        ));
    }
    Ok(evidence_access::source_runtime::open_factory(
        &source.source_path,
        &source.kind,
    )?)
}
pub(crate) struct CarvingRange<'a> {
    pub source_id: &'a str,
    pub offset: Option<u64>,
    pub length: Option<u64>,
}

pub(super) fn prepare(
    conn: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
    request: CarvingRange<'_>,
    input_fingerprint: &str,
) -> Result<(SharedReaderFactory, evidence_core::carving::CarveScope), CarvingError> {
    if request
        .length
        .is_some_and(|length| !(1..=1024 * 1024 * 1024).contains(&length))
    {
        return Err(CarvingError::InvalidInput(
            "Carving range exceeds task budget",
        ));
    }
    let factory = factory(conn, case, request.source_id)?;
    let offset = request.offset.unwrap_or(0);
    let remaining = factory
        .logical_size()
        .checked_sub(offset)
        .ok_or(CarvingError::InvalidInput("Carving offset outside source"))?;
    let length = request.length.unwrap_or(remaining.min(64 * 1024 * 1024));
    let scope = evidence_core::carving::CarveScope {
        source_id: request.source_id.to_owned(),
        revision: input_fingerprint.into(),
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
) -> Result<CarvedArtifact, CarvingError> {
    let value = |key: &str| {
        artifact
            .attrs
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or(CarvingError::InvalidProvenance(
                "Carving provenance is incomplete",
            ))
    };
    if !matches!(artifact.family.as_str(), "carving.png" | "carving.zip")
        || artifact.extractor_id.as_deref() != Some(artifact.family.as_str())
        || value("dataSourceId")? != source.0
    {
        return Err(CarvingError::InvalidProvenance(
            "Carving artifact source mismatch",
        ));
    }
    let expected_validator = if artifact.family == "carving.zip" {
        evidence_core::carving::ZIP_VALIDATOR_VERSION
    } else {
        evidence_core::carving::PNG_VALIDATOR_VERSION
    };
    if value("validatorVersion")? != expected_validator {
        return Err(CarvingError::InvalidProvenance(
            "Carving validator version mismatch",
        ));
    }
    let stored_revision: SourceRevisionRef =
        serde_json::from_value(artifact.attrs.get("sourceRevision").cloned().ok_or(
            CarvingError::InvalidProvenance("Carving source revision is missing"),
        )?)
        .map_err(|_| CarvingError::InvalidProvenance("Carving source revision is invalid"))?;
    if stored_revision != *reference {
        return Err(CarvingError::InputChanged);
    }
    Ok(CarvedArtifact {
        artifact_id: persistence_source::control::encode_source_scoped_id(source, &artifact.id.0),
        source_revision: stored_revision,
        input_fingerprint: value("inputFingerprint")?,
        view: value("view")?,
        offset: artifact
            .attrs
            .get("offset")
            .and_then(serde_json::Value::as_u64)
            .ok_or(CarvingError::InvalidProvenance(
                "Carving byte address is invalid",
            ))?,
        length: artifact
            .attrs
            .get("length")
            .and_then(serde_json::Value::as_u64)
            .ok_or(CarvingError::InvalidProvenance(
                "Carving byte length is invalid",
            ))?,
        sha256: value("sha256")?,
        validator_version: value("validatorVersion")?,
    })
}
pub(super) fn load(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    id: &str,
) -> Result<CarvedArtifact, CarvingError> {
    let (source, local) =
        persistence_source::control::parse_source_scoped_id("Carved artifact", id)?;
    let source_db =
        source_kernel::source_db::open_ready_source_read_only_by_id(conn, root, case, &source)?;
    let artifact = ArtifactRepo::new(&source_db.connection)
        .find_by_id(&local)?
        .ok_or(CarvingError::NotFound)?;
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
            .current(&case.0, &source.0)?
            .0;
    let result = from_artifact(&artifact, &source, &reference)?;
    if result.view != "logicalDisk"
        || result.input_fingerprint
            != source_revision_for(conn, root, case, &source.0, &result.validator_version)?
    {
        return Err(CarvingError::InputChanged);
    }
    Ok(result)
}
