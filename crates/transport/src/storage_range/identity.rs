use domain::structure as model;

use crate::proto::meow::{
    common::v1 as common,
    structure::{operations::v1 as wire, primitives::v1 as primitives},
};

pub(super) fn capture(value: model::SourceCaptureRef) -> common::SourceCaptureRef {
    common::SourceCaptureRef {
        source: Some(crate::binding::revision_to_proto(&value.source)),
        acquisition_id: value.acquisition_id.0,
    }
}

pub(super) fn range(value: model::ByteRange) -> primitives::ByteRange {
    primitives::ByteRange {
        start: value.start(),
        length: value.length(),
    }
}

pub(super) fn mapping(value: model::NativeMappingRef) -> wire::NativeMapping {
    wire::NativeMapping {
        view_id: value.view_id,
        adapter_id: value.adapter_id,
        adapter_version: value.adapter_version,
        mapping_sha256: value.mapping_sha256,
        version_witness_sha256: value.version_witness_sha256,
        object_version: value.object_version.0,
        native_versions: value
            .native_versions
            .into_iter()
            .map(native_version)
            .collect(),
    }
}

pub(super) fn algorithm(value: model::NativeAlgorithmRef) -> wire::NativeAlgorithm {
    wire::NativeAlgorithm {
        id: value.id,
        version: value.version,
        parameters_sha256: value.parameters_sha256,
        version_witness_sha256: value.version_witness_sha256,
    }
}

pub(super) fn address_space(value: model::AddressSpace) -> wire::AddressSpace {
    match value {
        model::AddressSpace::PhysicalByte => wire::AddressSpace::PhysicalByte,
        model::AddressSpace::LogicalBlock => wire::AddressSpace::LogicalBlock,
        model::AddressSpace::File => wire::AddressSpace::File,
        model::AddressSpace::Object => wire::AddressSpace::Object,
        model::AddressSpace::Key => wire::AddressSpace::Key,
        model::AddressSpace::Namespace => wire::AddressSpace::Namespace,
        model::AddressSpace::Event => wire::AddressSpace::Event,
        model::AddressSpace::RuntimeState => wire::AddressSpace::RuntimeState,
    }
}

fn md_metadata_version(value: model::MdMetadataVersion) -> wire::MdMetadataVersion {
    match value {
        model::MdMetadataVersion::V0_90 => wire::MdMetadataVersion::V090,
        model::MdMetadataVersion::V1_0 => wire::MdMetadataVersion::V10,
        model::MdMetadataVersion::V1_1 => wire::MdMetadataVersion::V11,
        model::MdMetadataVersion::V1_2 => wire::MdMetadataVersion::V12,
    }
}

pub(crate) fn native_version(value: model::NativeVersion) -> wire::NativeVersion {
    use wire::native_version::Version;
    let version = match value {
        model::NativeVersion::Btrfs {
            fsid,
            generation,
            device_count,
            mapping_sha256,
        } => Version::Btrfs(wire::BtrfsVersion {
            fsid,
            generation,
            device_count,
            mapping_sha256,
        }),
        model::NativeVersion::LvmLabel => Version::LvmLabel(primitives::Empty {}),
        model::NativeVersion::LvmCommitted { vg_uuid, seqno } => {
            Version::LvmCommitted(wire::LvmCommittedVersion { vg_uuid, seqno })
        }
        model::NativeVersion::Md {
            metadata_version,
            events,
        } => Version::Md(wire::MdVersion {
            metadata_version: md_metadata_version(metadata_version) as i32,
            events,
        }),
        model::NativeVersion::CephRbd {
            image_id,
            pool_id,
            snapshot_id,
            lineage_sha256,
        } => Version::CephRbd(wire::CephRbdVersion {
            image_id,
            pool_id,
            snapshot_id,
            lineage_sha256,
        }),
        model::NativeVersion::CephFs {
            filesystem_id,
            fsmap_epoch,
            mdsmap_epoch,
            namespace_input_sha256,
            journal_boundary_sha256,
        } => Version::CephFs(wire::CephFsVersion {
            filesystem_id,
            fsmap_epoch,
            mdsmap_epoch,
            namespace_input_sha256,
            journal_boundary_sha256,
        }),
    };
    wire::NativeVersion {
        version: Some(version),
    }
}
