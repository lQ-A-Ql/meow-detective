use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use domain::{structure::SourceRevisionRef, DataSourceId, DataSourceKind};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::{
    plan::{segment_digest, LVM_ADAPTER_VERSION, LVM_POLICY_VERSION},
    LvmPlanError, LvmVolumePlan, LvmVolumeSourcePlan,
};

pub struct RegisteredPvInput {
    pub source: SourceRevisionRef,
    /// An observed PV label location in this immutable source's byte space.
    pub offset: u64,
}

pub fn discover_volumes_from_registered_sources(
    connection: &rusqlite::Connection,
    case_root: &Path,
    inputs: &[RegisteredPvInput],
    cancel: &AtomicBool,
) -> Result<Vec<LvmVolumePlan>, LvmPlanError> {
    if inputs.is_empty() || inputs.len() > 1024 {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let revisions = SourceRevisionRepo::new(connection);
    let mut contents = BTreeMap::new();
    let mut snapshots = Vec::new();
    let mut physical = Vec::new();
    let mut scopes = Vec::new();
    for input in inputs {
        if input.source.case_id != inputs[0].source.case_id {
            return Err(LvmPlanError::InvalidContentIdentity);
        }
        revisions.require_current(&input.source)?;
        let scope =
            crate::structure_access::acquire_registered_scope(connection, case_root, &input.source)
                .map_err(std::io::Error::other)?;
        let (source, snapshot) = capture_input(connection, input, &mut contents, cancel)?;
        physical.push(source);
        snapshots.push(snapshot);
        scopes.push(scope);
    }
    let pool = super::mapping_cache::open(
        &physical,
        |source| {
            contents
                .get(&source.source_path)
                .cloned()
                .ok_or_else(|| std::io::Error::other("registered PV content is absent"))
        },
        cancel,
        None,
        None,
    )?;
    let group = pool.volume_group();
    if group.physical_volumes.len() != physical.len() {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let snapshot = crate::source_runtime::snapshot::SourceSnapshot::merged(&snapshots);
    let sources = physical
        .iter()
        .map(|source| {
            let content = contents
                .get(&source.source_path)
                .ok_or(LvmPlanError::InvalidContentIdentity)?;
            Ok(LvmVolumeSourcePlan {
                source_path: source.source_path.clone(),
                source_kind: content.source_kind.clone(),
                pv_uuid: source.pv_uuid.clone(),
                offset: source.offset,
                content: content.clone(),
            })
        })
        .collect::<Result<Vec<_>, LvmPlanError>>()?;
    let plans = pool
        .list_readable_volumes()
        .iter()
        .map(|(index, _)| {
            let volume = &group.logical_volumes[*index];
            Ok(LvmVolumePlan {
                schema_version: LvmVolumePlan::schema_version(),
                vg_uuid: group.id.clone(),
                vg_name: group.name.clone(),
                vg_seqno: group.seqno,
                vg_extent_size_sectors: group.extent_size,
                lv_uuid: volume.uuid.clone(),
                lv_name: volume.name.clone(),
                logical_size: volume.size_bytes,
                segment_sha256: segment_digest(group, volume)?,
                sources: sources.clone(),
                source_snapshot: snapshot.clone(),
                adapter_version: LVM_ADAPTER_VERSION.into(),
                policy_version: LVM_POLICY_VERSION.into(),
            })
        })
        .collect::<Result<Vec<_>, LvmPlanError>>()?;
    snapshot.validate()?;
    for scope in scopes {
        scope.validate()?;
    }
    for input in inputs {
        revisions.require_current(&input.source)?;
    }
    Ok(plans)
}

fn capture_input(
    connection: &rusqlite::Connection,
    input: &RegisteredPvInput,
    contents: &mut BTreeMap<String, crate::source_runtime::content::SourceContent>,
    cancel: &AtomicBool,
) -> Result<
    (
        crate::datasource_service::LvmPhysicalVolumeSource,
        crate::source_runtime::snapshot::SourceSnapshot,
    ),
    LvmPlanError,
> {
    let sources = DataSourceRepo::new(connection);
    let id = DataSourceId(input.source.source_id.clone());
    let kind = sources.source_kind(&id)?;
    if !matches!(
        kind,
        DataSourceKind::Raw
            | DataSourceKind::E01
            | DataSourceKind::MdRaid
            | DataSourceKind::LvmLogicalVolume
    ) {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let path = PathBuf::from(sources.source_path(&id)?).canonicalize()?;
    let key = path.to_string_lossy().into_owned();
    let snapshot = crate::source_runtime::snapshot::SourceSnapshot::capture_images(&[
        crate::datasource_service::LvmDiscoverySource::new(&path, kind.clone()),
    ])?;
    if !contents.contains_key(&key) {
        let content = crate::source_runtime::content::capture(&path, &kind, cancel)?;
        let (_, known) = SourceRevisionRepo::new(connection)
            .current(&input.source.case_id, &input.source.source_id)?;
        if known.logical_size != content.logical_size
            || matches!(kind, DataSourceKind::Raw | DataSourceKind::E01)
                && known.metadata_identity.as_deref() != Some(content.metadata_identity().as_str())
        {
            return Err(LvmPlanError::SourceContentChanged);
        }
        contents.insert(key.clone(), content);
    }
    let factory = crate::source_runtime::open_factory_with_cancel(&path, &kind, cancel)?;
    if input
        .offset
        .checked_add(2048)
        .is_none_or(|end| end > factory.logical_size())
    {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let mut reader = factory.open_reader_with_cancel(cancel)?;
    let label = fs_lvm::label::parse_pv_label(&mut *reader, input.offset)?;
    Ok((
        crate::datasource_service::LvmPhysicalVolumeSource {
            source_path: key,
            source_kind: Some(kind),
            offset: input.offset,
            pv_uuid: label.pv_uuid,
            pv_name: None,
        },
        snapshot,
    ))
}
