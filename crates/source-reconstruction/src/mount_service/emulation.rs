use std::path::PathBuf;

use domain::{CaseId, DataSourceId};
use evidence_core::FileSystemReader;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use transport::dto::{EmulationBootRouteDto, EmulationInstallDto, EmulationPreflightDto};

use super::{prepare_physical_mount_source, MountServiceError, PreparedPhysicalImageKind};
use evidence_access::partition_query_service::PartitionQueryRepo as PartitionRepo;
use source_kernel::source_db::{self, ReadySourceError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedEmulationSource {
    pub source_path: PathBuf,
    pub image_kind: PreparedPhysicalImageKind,
    pub source_identity_sha256: [u8; 32],
}

pub fn prepare_emulation_source(
    case_conn: &Connection,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<PreparedEmulationSource, MountServiceError> {
    let prepared = prepare_physical_mount_source(case_conn, data_source_id)?;
    let source_identity_sha256 =
        source_identity_sha256(case_id, data_source_id, prepared.image_kind);
    Ok(PreparedEmulationSource {
        source_path: prepared.source_path,
        image_kind: prepared.image_kind,
        source_identity_sha256,
    })
}

fn source_identity_sha256(
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    image_kind: PreparedPhysicalImageKind,
) -> [u8; 32] {
    let mut digest = Sha256::new();
    update_identity_field(&mut digest, b"meow-detective-emulation-source-identity-v1");
    update_identity_field(&mut digest, case_id.0.as_bytes());
    update_identity_field(&mut digest, data_source_id.0.as_bytes());
    update_identity_field(
        &mut digest,
        match image_kind {
            PreparedPhysicalImageKind::E01 => b"e01",
            PreparedPhysicalImageKind::Raw => b"raw",
            PreparedPhysicalImageKind::MdRaid => b"md_raid",
        },
    );
    digest.finalize().into()
}

fn update_identity_field(digest: &mut Sha256, value: &[u8]) {
    digest.update((value.len() as u64).to_le_bytes());
    digest.update(value);
}

/// Read-only pre-flight: locates the operating system installations and
/// their bypass feasibility. The probe branches on the data source platform
/// recorded at import: Windows installs are located from their registry
/// hives (OSDATA/SAM/utilman), Linux installs from `/etc/os-release`. An
/// `unknown` platform is probed for Windows first, then Linux — the
/// persisted platform is never rewritten.
pub fn emulation_preflight(
    case_conn: &Connection,
    case_root: &std::path::Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<EmulationPreflightDto, MountServiceError> {
    super::preflight_cache::read(case_conn, case_root, case_id, data_source_id)
}

pub(super) fn inspect_preflight(
    case_conn: &Connection,
    case_root: &std::path::Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<super::preflight_cache::Facts, MountServiceError> {
    if super::emulation_media::is_composed_source(case_conn, data_source_id)? {
        return super::emulation_media_preflight::inspect(
            case_conn,
            case_root,
            case_id,
            data_source_id,
        );
    }
    prepare_physical_mount_source(case_conn, data_source_id)?;
    let source =
        source_db::open_ready_source_read_only_by_id(case_conn, case_root, case_id, data_source_id)
            .map_err(preflight_source_error)?;
    let platform = DataSourceRepo::new(case_conn)
        .find_storage(data_source_id)?
        .map(|storage| storage.platform)
        .unwrap_or_default();
    let repo = FileRepo::new(&source.connection);
    let _store = persistence_source::detail::require_source_store(&source.connection)?;
    let direct_volume = super::emulation_layout::direct_volume(case_conn, case_id, data_source_id)?;
    let mut preflight =
        match platform.as_str() {
            "linux" => linux_preflight(case_conn, case_id, &source, &repo, data_source_id),
            "windows" => windows_preflight(case_conn, case_id, &source, &repo, data_source_id).map(
                |preflight| super::preflight_cache::Facts {
                    preflight,
                    guest: None,
                },
            ),
            _ => {
                let dto = windows_preflight(case_conn, case_id, &source, &repo, data_source_id)?;
                if dto.installs.is_empty() {
                    return linux_preflight(case_conn, case_id, &source, &repo, data_source_id)
                        .map(|mut facts| {
                            if direct_volume.is_some() {
                                facts.preflight.recommended_boot_route =
                                    EmulationBootRouteDto::RecoveryMedia;
                            }
                            facts.preflight.direct_volume = direct_volume;
                            facts
                        });
                }
                Ok(super::preflight_cache::Facts {
                    preflight: dto,
                    guest: None,
                })
            }
        }?;
    if direct_volume.is_some() {
        preflight.preflight.recommended_boot_route = EmulationBootRouteDto::RecoveryMedia;
    }
    preflight.preflight.direct_volume = direct_volume;
    Ok(preflight)
}

fn windows_preflight(
    case_conn: &Connection,
    case_id: &CaseId,
    source: &source_kernel::source_db::ReadySourceConnection,
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
) -> Result<EmulationPreflightDto, MountServiceError> {
    let mut installs = Vec::new();
    for partition in
        PartitionRepo::new(&source.connection).find_by_data_source(&data_source_id.0)?
    {
        let partition_index = partition.partition_index as usize;
        if !path_present(
            repo,
            data_source_id,
            partition_index,
            "Windows/System32/config/SYSTEM",
        )? {
            continue;
        }
        let utilman = path_present(
            repo,
            data_source_id,
            partition_index,
            "Windows/System32/utilman.exe",
        )?;
        let cmd = path_present(
            repo,
            data_source_id,
            partition_index,
            "Windows/System32/cmd.exe",
        )?;
        installs.push(EmulationInstallDto {
            partition_index: partition_index as u32,
            platform: transport::dto::EmulationInstallPlatformDto::Windows,
            osdata_present: path_present(
                repo,
                data_source_id,
                partition_index,
                "Windows/System32/config/OSDATA",
            )?,
            sam_present: path_present(
                repo,
                data_source_id,
                partition_index,
                "Windows/System32/config/SAM",
            )?,
            utilman_bypass_available: utilman && cmd,
            osdata_empty: None,
            os_release_pretty_name: None,
            kernel_present: None,
            fstab_present: None,
            boot_risk_notes: Vec::new(),
        });
    }
    enrich_installs_from_fs(case_conn, case_id, data_source_id, source, &mut installs);
    let recommended_boot_route = if installs.iter().any(|install| install.osdata_present) {
        EmulationBootRouteDto::RecoveryMedia
    } else {
        EmulationBootRouteDto::DirectSystem
    };
    Ok(EmulationPreflightDto {
        data_source_id: data_source_id.0.clone(),
        media_plan: None,
        direct_volume: None,
        installs,
        recommended_boot_route,
        maintenance_tool_available: false,
    })
}

/// Linux pre-flight: catalog detection plus a filesystem enrichment that
/// reads the distro identity and boot prerequisites. Direct boot is always
/// the recommended route — no OSDATA-style blocker exists and the
/// maintenance CD is a Windows PE concept.
pub(super) fn linux_preflight(
    case_conn: &Connection,
    case_id: &CaseId,
    source: &source_kernel::source_db::ReadySourceConnection,
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
) -> Result<super::preflight_cache::Facts, MountServiceError> {
    let partitions = PartitionRepo::new(&source.connection);
    let records = partitions.find_by_data_source(&data_source_id.0)?;
    let mut installs =
        super::emulation_linux::linux_installs_from_catalog(repo, data_source_id, &records)?;
    let ds_repo = DataSourceRepo::new(case_conn);
    let path = ds_repo.source_path(data_source_id)?;
    let kind = ds_repo.source_kind(data_source_id)?;
    let context = EvidenceContext::new(&case_id.0, std::path::Path::new(&path), &kind);
    super::emulation_linux::enrich_linux_installs_from_fs(
        &context,
        &partitions,
        data_source_id,
        &mut installs,
    );
    super::emulation_linux_boot::annotate_boot_path_risk(&context, &mut installs);
    super::emulation_linux_boot::annotate_xfs_log_risk(
        &context,
        &partitions,
        data_source_id,
        &mut installs,
    )?;
    super::emulation_linux_boot::annotate_ext4_journal_risk(
        &context,
        &partitions,
        data_source_id,
        &mut installs,
    )?;
    let guest = super::emulation_linux::inspect_guest_profile(&context, &records)?;
    Ok(super::preflight_cache::Facts {
        guest: Some(guest),
        preflight: EmulationPreflightDto {
            data_source_id: data_source_id.0.clone(),
            media_plan: None,
            direct_volume: None,
            installs,
            recommended_boot_route: EmulationBootRouteDto::DirectSystem,
            maintenance_tool_available: false,
        },
    })
}

fn path_present(
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
    partition_index: usize,
    path: &str,
) -> Result<bool, MountServiceError> {
    Ok(repo
        .find_by_partition_and_path_ci(data_source_id, partition_index, path)?
        .is_some())
}

/// The file catalog is inode-keyed: hard-linked system binaries such as
/// `cmd.exe` and `Utilman.exe` appear only under their WinSxS payload name,
/// and OSDATA/SAM probes can likewise miss, so a catalog miss must fall back
/// to the NTFS directory index (ground truth) before declaring a capability
/// absent. The same listing also decides whether a present OSDATA directory
/// is empty. Failures here are non-fatal — the catalog verdict stands.
fn enrich_installs_from_fs(
    case_conn: &Connection,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    source: &source_kernel::source_db::ReadySourceConnection,
    installs: &mut [EmulationInstallDto],
) {
    if installs.is_empty() {
        return;
    }
    let repo = DataSourceRepo::new(case_conn);
    let (source_path, source_kind) = match repo
        .source_path(data_source_id)
        .and_then(|path| repo.source_kind(data_source_id).map(|kind| (path, kind)))
    {
        Ok(parts) => parts,
        Err(error) => {
            tracing::warn!(error = %error, "install fs fallback: source metadata unavailable");
            return;
        }
    };
    let context =
        EvidenceContext::new(&case_id.0, std::path::Path::new(&source_path), &source_kind);
    let partitions = PartitionRepo::new(&source.connection);
    for install in installs.iter_mut() {
        let Some(probe) = probe_install_from_fs(
            &context,
            &case_id.0,
            &partitions,
            data_source_id,
            install.partition_index,
        ) else {
            tracing::warn!(
                partition_index = install.partition_index,
                "install fs fallback: partition could not be probed"
            );
            continue;
        };
        install.utilman_bypass_available |= probe.utilman_bypass_available;
        install.osdata_present |= probe.osdata_present;
        install.sam_present |= probe.sam_present;
        if install.osdata_present {
            install.osdata_empty = probe.osdata_empty;
        }
    }
}

pub(crate) struct EvidenceContext {
    pub(crate) source_path: std::path::PathBuf,
    pub(crate) kind: domain::DataSourceKind,
    pub(crate) case_id: String,
    pub(crate) lvm: std::cell::RefCell<evidence_access::file_service::LvmPoolRequestCache>,
    pub(crate) filesystems:
        std::cell::RefCell<lru::LruCache<u32, std::rc::Rc<dyn FileSystemReader>>>,
}

impl EvidenceContext {
    pub(crate) fn new(
        case_id: &str,
        path: &std::path::Path,
        kind: &domain::DataSourceKind,
    ) -> Self {
        Self {
            source_path: path.to_path_buf(),
            kind: kind.clone(),
            case_id: case_id.into(),
            lvm: Default::default(),
            filesystems: std::cell::RefCell::new(lru::LruCache::new(
                std::num::NonZeroUsize::new(2).unwrap(),
            )),
        }
    }
    pub(crate) fn reader(&self) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> {
        evidence_access::file_service::open_host_evidence_reader(
            &self.kind.to_string(),
            &self.source_path,
            &self.case_id,
        )
        .map_err(std::io::Error::other)
    }
}

/// Ground-truth capability probe from the NTFS directory index.
struct FsInstallProbe {
    utilman_bypass_available: bool,
    osdata_present: bool,
    /// `Some` only when OSDATA exists as a directory whose children could be
    /// listed.
    osdata_empty: Option<bool>,
    sam_present: bool,
}

/// Returns `None` when the partition is unavailable for a filesystem-level
/// probe.
fn probe_install_from_fs(
    context: &EvidenceContext,
    case_id: &str,
    partitions: &PartitionRepo<'_>,
    data_source_id: &DataSourceId,
    partition_index: u32,
) -> Option<FsInstallProbe> {
    let record = partitions
        .find_by_data_source_and_index(&data_source_id.0, partition_index as usize)
        .ok()??;
    let reader = evidence_access::file_service::open_host_evidence_reader(
        &context.kind.to_string(),
        &context.source_path,
        case_id,
    )
    .ok()?;
    let length = (record.length > 0).then_some(record.length);
    let window = evidence_core::PartitionWindowReader::new(reader, record.offset, length).ok()?;
    let fs = fs_ntfs::NtfsReader::open(Box::new(window), 0).ok()?;
    let system32 = fs.list_children("Windows/System32").ok()?;
    let config = fs.list_children("Windows/System32/config").ok()?;
    let present = |nodes: &[evidence_core::FsNode], name: &str| {
        nodes
            .iter()
            .any(|node| !node.is_dir && node.name.eq_ignore_ascii_case(name))
    };
    let osdata_node = config
        .iter()
        .find(|node| node.name.eq_ignore_ascii_case("OSDATA"));
    let osdata_empty = match osdata_node {
        Some(node) if node.is_dir => fs
            .list_children("Windows/System32/config/OSDATA")
            .ok()
            .map(|children| children.is_empty()),
        _ => None,
    };
    Some(FsInstallProbe {
        utilman_bypass_available: present(&system32, "utilman.exe")
            && present(&system32, "cmd.exe"),
        osdata_present: osdata_node.is_some(),
        osdata_empty,
        sam_present: present(&config, "SAM"),
    })
}

fn preflight_source_error(error: ReadySourceError) -> MountServiceError {
    match error {
        ReadySourceError::Db(error) => MountServiceError::Database(error),
        ReadySourceError::NotFound { .. } => MountServiceError::NotFound("data source".to_string()),
        other => MountServiceError::SourceNotReady(other.to_string()),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/emulation.rs"]
mod tests;
