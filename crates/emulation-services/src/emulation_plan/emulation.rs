use domain::emulation::{
    EmulationBootRoute as EmulationBootRouteDto, EmulationInstall as EmulationInstallDto,
    EmulationPreflight as EmulationPreflightDto,
};
use domain::{CaseId, DataSourceId};
use evidence_access::storage_pools as pools;
use evidence_access::structure_access as inspection;
use evidence_core::FileSystemReader;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadSession};

use super::EmulationPlanError;
use evidence_access::datasource_service::PartitionQueryRepo as PartitionRepo;
use source_kernel::source_db::{self, ReadySourceError};

/// Read-only pre-flight: locates the operating system installations and
/// their bypass feasibility. The probe branches on the data source platform
/// recorded at import: Windows installs are located from their registry
/// hives (OSDATA/SAM/utilman), Linux installs from `/etc/os-release`. An
/// `unknown` platform is probed for Windows first, then Linux — the
/// persisted platform is never rewritten.
pub fn emulation_preflight(
    case_conn: &mut CaseReadSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<EmulationPreflightDto, EmulationPlanError> {
    super::preflight_cache::read(case_conn, case_root, case_id, data_source_id)
}

pub(super) fn inspect_preflight(
    case_conn: &impl CaseReadAccess,
    case_root: &std::path::Path,
    case_id: &CaseId,
    input: &super::emulation_resources::ResolvedInput,
) -> Result<super::preflight_cache::Facts, EmulationPlanError> {
    let data_source_id = &input.source.id;
    if let Some(plan) = &input.plan {
        return super::emulation_media_preflight::inspect(
            case_conn,
            case_root,
            case_id,
            data_source_id,
            plan,
            &input.scope,
        );
    }
    let context = EvidenceContext::new(
        &case_id.0,
        &input.source.source_path,
        &input.source.kind,
        input.scope.clone(),
    );
    let source =
        source_db::open_ready_source_read_only_by_id(case_conn, case_root, case_id, data_source_id)
            .map_err(preflight_source_error)?;
    let platform = DataSourceRepo::new(case_conn)
        .find_storage(data_source_id)?
        .map(|storage| storage.platform)
        .unwrap_or_default();
    let repo = FileRepo::new(&source.connection);
    let _store = persistence_source::runtime::require_source_store(&source.connection)?;
    let mut reader = super::emulation_media_reader::open_for_scope(
        case_conn,
        case_root,
        case_id,
        &input.source,
        &input.scope,
    )?;
    let direct_volume = evidence_access::datasource_service::probe_direct_ntfs_volume(&mut reader)?;
    let mut preflight = match platform.as_str() {
        "linux" => linux_preflight(&context, &source, &repo, data_source_id),
        "windows" => windows_preflight(&context, &source, &repo, data_source_id).map(|preflight| {
            super::preflight_cache::Facts {
                preflight,
                guest: None,
                media: Vec::new(),
            }
        }),
        _ => {
            let dto = windows_preflight(&context, &source, &repo, data_source_id)?;
            if dto.installs.is_empty() {
                return linux_preflight(&context, &source, &repo, data_source_id).map(
                    |mut facts| {
                        if direct_volume.is_some() {
                            facts.preflight.recommended_boot_route =
                                EmulationBootRouteDto::RecoveryMedia;
                        }
                        facts.preflight.direct_volume = direct_volume;
                        facts
                    },
                );
            }
            Ok(super::preflight_cache::Facts {
                preflight: dto,
                guest: None,
                media: Vec::new(),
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
    context: &EvidenceContext,
    source: &source_kernel::source_db::ReadySourceConnection<persistence_source::SourceReadSession>,
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
) -> Result<EmulationPreflightDto, EmulationPlanError> {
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
            platform: domain::emulation::EmulationInstallPlatform::Windows,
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
    enrich_installs_from_fs(context, data_source_id, source, &mut installs)?;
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
    context: &EvidenceContext,
    source: &source_kernel::source_db::ReadySourceConnection<persistence_source::SourceReadSession>,
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
) -> Result<super::preflight_cache::Facts, EmulationPlanError> {
    let partitions = PartitionRepo::new(&source.connection);
    let records = partitions.find_by_data_source(&data_source_id.0)?;
    let mut installs =
        super::emulation_linux::linux_installs_from_catalog(repo, data_source_id, &records)?;
    let controllers = super::emulation_linux::enrich_linux_installs_from_fs(
        context,
        &partitions,
        data_source_id,
        &mut installs,
    )?;
    super::emulation_linux_boot::annotate_boot_path_risk(context, &mut installs)?;
    super::emulation_linux_boot::annotate_xfs_log_risk(
        context,
        &partitions,
        data_source_id,
        &mut installs,
    )?;
    super::emulation_linux_boot::annotate_ext4_journal_risk(
        context,
        &partitions,
        data_source_id,
        &mut installs,
    )?;
    let guest = if matches!(context.kind, domain::DataSourceKind::LvmLogicalVolume) {
        None
    } else {
        Some(super::emulation_linux::inspect_guest_profile(
            context,
            &records,
            controllers,
        )?)
    };
    Ok(super::preflight_cache::Facts {
        guest,
        media: Vec::new(),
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
) -> Result<bool, EmulationPlanError> {
    Ok(repo
        .find_by_partition_and_path_ci(data_source_id, partition_index, path)?
        .is_some())
}

/// Resolve hard-linked binaries through the NTFS directory index and inspect
/// OSDATA contents for the preflight capability report.
fn enrich_installs_from_fs(
    context: &EvidenceContext,
    data_source_id: &DataSourceId,
    source: &source_kernel::source_db::ReadySourceConnection<persistence_source::SourceReadSession>,
    installs: &mut [EmulationInstallDto],
) -> Result<(), EmulationPlanError> {
    if installs.is_empty() {
        return Ok(());
    }
    let partitions = PartitionRepo::new(&source.connection);
    for install in installs.iter_mut() {
        let probe = probe_install_from_fs(
            context,
            &partitions,
            data_source_id,
            install.partition_index,
        )?;
        install.utilman_bypass_available |= probe.utilman_bypass_available;
        install.osdata_present |= probe.osdata_present;
        install.sam_present |= probe.sam_present;
        if install.osdata_present {
            install.osdata_empty = probe.osdata_empty;
        }
    }
    Ok(())
}

pub(crate) struct EvidenceContext {
    pub(crate) source_path: std::path::PathBuf,
    pub(crate) kind: domain::DataSourceKind,
    pub(crate) case_id: String,
    pub(super) scope: source_kernel::source_runtime::SourceReadScope,
    pub(crate) lvm: std::cell::RefCell<pools::LvmPoolRequestCache>,
    pub(crate) filesystems:
        std::cell::RefCell<lru::LruCache<u32, std::rc::Rc<dyn FileSystemReader>>>,
}

impl EvidenceContext {
    pub(crate) fn new(
        case_id: &str,
        path: &std::path::Path,
        kind: &domain::DataSourceKind,
        scope: source_kernel::source_runtime::SourceReadScope,
    ) -> Self {
        Self {
            source_path: path.to_path_buf(),
            kind: kind.clone(),
            case_id: case_id.into(),
            scope,
            lvm: Default::default(),
            filesystems: std::cell::RefCell::new(lru::LruCache::new(
                const { std::num::NonZeroUsize::new(2).expect("non-zero filesystem cache size") },
            )),
        }
    }
    pub(crate) fn reader(&self) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> {
        let reader = evidence_access::file_service::open_host_evidence_reader(
            &self.kind.to_string(),
            &self.source_path,
            &self.case_id,
        )
        .map_err(std::io::Error::other)?;
        self.scope.wrap(reader)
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

fn probe_install_from_fs(
    context: &EvidenceContext,
    partitions: &PartitionRepo<'_>,
    data_source_id: &DataSourceId,
    partition_index: u32,
) -> Result<FsInstallProbe, EmulationPlanError> {
    let record = partitions
        .find_by_data_source_and_index(&data_source_id.0, partition_index as usize)?
        .ok_or_else(|| EmulationPlanError::NotFound("Windows system partition".into()))?;
    let reader = context.reader()?;
    let length = (record.length > 0).then_some(record.length);
    let window = evidence_core::PartitionWindowReader::new(reader, record.offset, length)?;
    let fs = inspection::NtfsReader::open(Box::new(window), 0)?;
    let system32 = fs.list_children("Windows/System32")?;
    let config = fs.list_children("Windows/System32/config")?;
    let present = |nodes: &[evidence_core::FsNode], name: &str| {
        nodes
            .iter()
            .any(|node| !node.is_dir && node.name.eq_ignore_ascii_case(name))
    };
    let osdata_node = config
        .iter()
        .find(|node| node.name.eq_ignore_ascii_case("OSDATA"));
    let osdata_empty = match osdata_node {
        Some(node) if node.is_dir => Some(
            fs.list_children("Windows/System32/config/OSDATA")?
                .is_empty(),
        ),
        _ => None,
    };
    Ok(FsInstallProbe {
        utilman_bypass_available: present(&system32, "utilman.exe")
            && present(&system32, "cmd.exe"),
        osdata_present: osdata_node.is_some(),
        osdata_empty,
        sam_present: present(&config, "SAM"),
    })
}

fn preflight_source_error(error: ReadySourceError) -> EmulationPlanError {
    match error {
        ReadySourceError::Db(error) => EmulationPlanError::Database(error),
        ReadySourceError::NotFound { .. } => {
            EmulationPlanError::NotFound("data source".to_string())
        }
        other => EmulationPlanError::SourceNotReady(other.to_string()),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation.rs"]
mod tests;
