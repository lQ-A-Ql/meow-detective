use containers_bolt::{BoltEntry, BoltMetadata, BoltReadReport, BoltWorkerInput};
use prost::Message;
use transport::proto::meow::worker::bolt::v1 as wire;

use super::BoltReadError;

pub(super) fn request(input: &BoltWorkerInput) -> Result<Vec<u8>, BoltReadError> {
    let options = &input.options;
    let message = wire::ReadRequest {
        protocol_version: wire::ProtocolVersion::V1 as i32,
        request_id: input.request_id.clone(),
        input_path: input
            .input_path
            .to_str()
            .ok_or(BoltReadError::InvalidInput)?
            .into(),
        input_size: input.input_size,
        input_sha256: input.input_sha256.to_vec(),
        options: Some(wire::ReadOptions {
            prefix: options.prefix.clone(),
            record_keys: options.record_keys.clone(),
            value_keys: options.value_keys.clone(),
            parent_depth: depth(options.parent_depth)?,
            bucket_parent_depth: depth(options.bucket_parent_depth)?,
            parent_suffix: options.parent_suffix.clone(),
            include_buckets: options.include_buckets,
            max_file_bytes: options.max_file_bytes,
            max_entries: u32::try_from(options.max_entries)
                .map_err(|_| BoltReadError::InvalidInput)?,
            max_depth: u32::try_from(options.max_depth).map_err(|_| BoltReadError::InvalidInput)?,
            max_output_bytes: options.max_output_bytes as u64,
        }),
        limits: Some(wire::ResourceLimits {
            memory_limit_bytes: input.limits.memory_limit_bytes,
            max_runtime_millis: input.limits.max_runtime_millis,
        }),
    };
    if message.encoded_len() > 128 * 1024 {
        return Err(BoltReadError::InputLimit);
    }
    Ok(message.encode_to_vec())
}

fn depth(value: Option<usize>) -> Result<Option<u32>, BoltReadError> {
    value
        .map(|depth| u32::try_from(depth).map_err(|_| BoltReadError::InvalidInput))
        .transpose()
}

pub(super) fn report(
    input: &BoltWorkerInput,
    bytes: &[u8],
) -> Result<BoltReadReport, BoltReadError> {
    let response = wire::ReadResponse::decode(bytes)?;
    if response.protocol_version != wire::ProtocolVersion::V1 as i32
        || response.request_id != input.request_id
    {
        return Err(BoltReadError::InvalidResponse);
    }
    match response.result.ok_or(BoltReadError::InvalidResponse)? {
        wire::read_response::Result::Complete(verified) => {
            if verified.input_sha256 != input.input_sha256 {
                return Err(BoltReadError::InvalidResponse);
            }
            let report = verified.report.ok_or(BoltReadError::InvalidResponse)?;
            let metadata = report.metadata.ok_or(BoltReadError::InvalidResponse)?;
            Ok(BoltReadReport {
                metadata: BoltMetadata {
                    page_size: metadata.page_size,
                    txid: metadata.txid,
                    metadata_checksum_verified: metadata.metadata_checksum_verified,
                },
                entries: report
                    .entries
                    .into_iter()
                    .map(|entry| BoltEntry {
                        bucket_path: entry.bucket_path,
                        key: entry.key,
                        value_length: entry.value_length,
                        value: entry.value,
                        is_bucket: entry.is_bucket,
                    })
                    .collect(),
                visited_entries: report.visited_entries,
                visited_buckets: report.visited_buckets,
                missing_bucket: report.missing_bucket.map(|index| index as usize),
            })
        }
        wire::read_response::Result::Failed(failure) => Err(failure_error(failure.code)),
    }
}

fn failure_error(code: i32) -> BoltReadError {
    match wire::ReadFailureCode::try_from(code) {
        Ok(wire::ReadFailureCode::InputChanged) => BoltReadError::InputChanged,
        Ok(wire::ReadFailureCode::Io) => BoltReadError::Io(std::io::Error::other(
            "Bolt worker could not read its input",
        )),
        Ok(wire::ReadFailureCode::InvalidOptions) => BoltReadError::InvalidInput,
        Ok(wire::ReadFailureCode::InputLimit) => BoltReadError::InputLimit,
        Ok(wire::ReadFailureCode::EntryLimit) => BoltReadError::EntryLimit,
        Ok(wire::ReadFailureCode::DepthLimit) => BoltReadError::DepthLimit,
        Ok(wire::ReadFailureCode::OutputLimit) => BoltReadError::OutputLimit,
        Ok(wire::ReadFailureCode::Decode) => BoltReadError::Decode,
        Ok(wire::ReadFailureCode::Unspecified) | Err(_) => BoltReadError::InvalidResponse,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/bolt_reader_service/protocol.rs"]
mod tests;
