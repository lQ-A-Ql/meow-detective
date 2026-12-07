use crate::proto::meow::emulation::v1 as wire;
use domain::emulation as model;

pub fn preflight(value: model::EmulationPreflight) -> wire::Preflight {
    wire::Preflight {
        data_source_id: value.data_source_id,
        media_plan: value.media_plan.map(|plan| wire::MediaPlan {
            media: plan
                .media
                .into_iter()
                .map(|medium| wire::Medium {
                    data_source_id: medium.data_source_id,
                    name: medium.name,
                    kind: medium.kind,
                    source_revision: medium.source_revision,
                    logical_bytes: medium.logical_bytes,
                })
                .collect(),
            boot_data_source_id: plan.boot_data_source_id,
            firmware: plan.firmware,
            blockers: plan.blockers,
        }),
        direct_volume: value.direct_volume.map(|volume| wire::DirectNtfsVolume {
            bytes_per_sector: volume.bytes_per_sector,
            logical_media_bytes: volume.logical_media_bytes,
            declared_volume_bytes: volume.declared_volume_bytes,
            verified_extent_bytes: volume.verified_extent_bytes,
            volume_serial: volume.volume_serial,
        }),
        installs: value.installs.into_iter().map(install).collect(),
        recommended_boot_route: match value.recommended_boot_route {
            model::EmulationBootRoute::RecoveryMedia => wire::BootRoute::RecoveryMedia,
            model::EmulationBootRoute::DirectSystem => wire::BootRoute::DirectSystem,
        } as i32,
        maintenance_tool_available: value.maintenance_tool_available,
    }
}

fn install(value: model::EmulationInstall) -> wire::Install {
    wire::Install {
        partition_index: value.partition_index,
        platform: match value.platform {
            model::EmulationInstallPlatform::Windows => wire::InstallPlatform::Windows,
            model::EmulationInstallPlatform::Linux => wire::InstallPlatform::Linux,
        } as i32,
        osdata_present: value.osdata_present,
        sam_present: value.sam_present,
        utilman_bypass_available: value.utilman_bypass_available,
        osdata_empty: value.osdata_empty,
        os_release_pretty_name: value.os_release_pretty_name,
        kernel_present: value.kernel_present,
        fstab_present: value.fstab_present,
        boot_risk_notes: value.boot_risk_notes,
    }
}
