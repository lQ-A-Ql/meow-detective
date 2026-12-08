use domain::evidence_io::BoundFilePreview;
use fs_ntfs::{ForensicDataRun, NtfsTechnicalAttribute, NtfsTechnicalFile};
use prost::Message;

use transport::{proto::meow::preview::ntfs::v1 as wire, CommandError};

pub(crate) fn response(
    result: Result<BoundFilePreview<NtfsTechnicalFile>, CommandError>,
) -> Vec<u8> {
    use wire::technical_file_response::Result;
    wire::TechnicalFileResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::TechnicalFile {
                    inode: value.value.inode,
                    sequence_number: value.value.sequence_number.into(),
                    flags: value.value.flags.into(),
                    parent_reference: value.value.parent_reference,
                    record_offset: value.value.record_offset,
                    record_size: value.value.record_size,
                    record_raw: value.value.record_raw,
                    record_decoded: value.value.record_decoded,
                    source_ranges: value
                        .value
                        .source_ranges
                        .into_iter()
                        .map(|range| wire::SourceRange {
                            record_offset: range.record_offset,
                            source_offset: range.source_offset,
                            length: range.length,
                        })
                        .collect(),
                    attributes: value.value.attributes.into_iter().map(attribute).collect(),
                    binding: Some(
                        transport::binding::to_proto(&value.binding)
                            .map_err(|_| CommandError::internal("Invalid NTFS preview binding"))?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(value),
                Err(error) => Result::Error(transport::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

fn attribute(value: NtfsTechnicalAttribute) -> wire::Attribute {
    wire::Attribute {
        record_offset: value.record_offset,
        attribute_type: value.attribute_type,
        name: value.name,
        instance: value.instance.into(),
        non_resident: value.non_resident,
        allocated_size: value.allocated_size,
        real_size: value.real_size,
        initialized_size: value.initialized_size,
        raw: value.raw,
        data_runs: value.data_runs.into_iter().map(data_run).collect(),
    }
}

fn data_run(value: ForensicDataRun) -> wire::DataRun {
    wire::DataRun {
        header: value.header.into(),
        length_field_size: value.length_field_size.into(),
        offset_field_size: value.offset_field_size.into(),
        cluster_count: value.cluster_count,
        relative_lcn: value.relative_lcn,
        absolute_lcn: value.absolute_lcn,
        logical_offset: value.logical_offset,
        raw: value.raw,
        physical_offset: value.physical_offset,
    }
}
