use std::path::{Path, PathBuf};

use domain::structure::StructureBootstrapSourceKind;
use evidence_core::EvidenceReader;
use source_kernel::resource_budget::ResourceError;

use evidence_access::source_runtime::snapshot::SourceSnapshot;

use super::{capture::input_io, StructureIntakeServiceError};

pub(super) fn source_path(
    kind: StructureBootstrapSourceKind,
    path: &Path,
) -> Result<PathBuf, StructureIntakeServiceError> {
    match kind {
        StructureBootstrapSourceKind::LocalDisk => {
            if !evidence_core::LocalDiskReader::is_supported_path(path) {
                return Err(StructureIntakeServiceError::UnsupportedSource { kind });
            }
            Ok(path.to_path_buf())
        }
        StructureBootstrapSourceKind::NestedRange => Ok(path.to_path_buf()),
        _ => {
            let path = path.canonicalize().map_err(input_io)?;
            let accepted = if kind == StructureBootstrapSourceKind::LogicalDirectory {
                path.is_dir()
            } else {
                path.is_file()
            };
            if !accepted {
                return Err(StructureIntakeServiceError::UnsupportedSource { kind });
            }
            if kind == StructureBootstrapSourceKind::E01File {
                let name = path.file_name().and_then(|value| value.to_str());
                let base = path.file_stem().and_then(|value| value.to_str());
                if name.zip(base).and_then(|(name, base)| {
                    evidence_access::hash_service::e01_segment_index(name, base)
                }) != Some(1)
                {
                    return Err(StructureIntakeServiceError::InvalidAuthorization);
                }
            }
            Ok(path)
        }
    }
}

pub(super) fn inspect(
    requested: StructureBootstrapSourceKind,
    path: &Path,
) -> Result<(StructureBootstrapSourceKind, SourceSnapshot), StructureIntakeServiceError> {
    use StructureBootstrapSourceKind as Kind;
    if !matches!(
        requested,
        Kind::RawFile | Kind::FlatVmdk | Kind::VirtualDiskFile
    ) {
        return Ok((requested, snapshot(requested, path)?));
    }
    let _admission =
        evidence_access::source_runtime::resources::raw_parse(None).map_err(|error| {
            match ResourceError::find(&error) {
                Some(error) => StructureIntakeServiceError::Resource(*error),
                None => input_io(error),
            }
        })?;
    let reader = evidence_core::RawImageReader::open(path).map_err(input_io)?;
    let actual = match reader.info().kind.as_str() {
        "raw" => Kind::RawFile,
        "vmdk" => Kind::FlatVmdk,
        _ => Kind::VirtualDiskFile,
    };
    if requested != Kind::RawFile && requested != actual {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    Ok((
        actual,
        SourceSnapshot::capture(reader.backing_paths()).map_err(input_io)?,
    ))
}

pub(super) fn snapshot(
    kind: StructureBootstrapSourceKind,
    path: &Path,
) -> Result<SourceSnapshot, StructureIntakeServiceError> {
    match kind {
        StructureBootstrapSourceKind::LocalDisk | StructureBootstrapSourceKind::NestedRange => {
            Ok(SourceSnapshot::default())
        }
        StructureBootstrapSourceKind::RawFile
        | StructureBootstrapSourceKind::LogicalDirectory
        | StructureBootstrapSourceKind::LogicalArchive
        | StructureBootstrapSourceKind::AndroidSparse => {
            SourceSnapshot::capture(&[path.to_path_buf()]).map_err(input_io)
        }
        _ => {
            let source = evidence_access::datasource_service::LvmDiscoverySource::new(
                path.to_str()
                    .ok_or(StructureIntakeServiceError::InvalidLocator)?,
                kind.data_source_kind(),
            );
            SourceSnapshot::capture_images(&[source]).map_err(input_io)
        }
    }
}
