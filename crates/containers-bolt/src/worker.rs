mod input;
mod limits;
mod output;

use crate::{read_bolt_file, BoltError, BoltReadReport, BoltWorkerInput};
use transport::proto::meow::worker::bolt::v1 as wire;

pub fn exit_code() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Bolt worker failed: {error}");
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::FileTooLarge)
            {
                12
            } else {
                2
            }
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let request = input::request()?;
    limits::apply(&request.limits)?;
    let result = match execute(&request) {
        Ok(report) => wire::read_response::Result::Complete(wire::VerifiedRead {
            input_sha256: request.input_sha256.to_vec(),
            report: Some(project(report)),
        }),
        Err(code) => wire::read_response::Result::Failed(wire::ReadFailure { code: code as i32 }),
    };
    let response = wire::ReadResponse {
        protocol_version: wire::ProtocolVersion::V1 as i32,
        request_id: request.request_id,
        result: Some(result),
    };
    output::write(&response, request.options.max_output_bytes as u64)?;
    Ok(())
}

fn execute(request: &BoltWorkerInput) -> Result<BoltReadReport, wire::ReadFailureCode> {
    let input = input::verify_file(request).map_err(|error| match error {
        input::InputError::Changed => wire::ReadFailureCode::InputChanged,
        input::InputError::Io(_) => wire::ReadFailureCode::Io,
    })?;
    read_bolt_file(input, &request.options).map_err(|error| match error {
        BoltError::Io(_) => wire::ReadFailureCode::Io,
        BoltError::Backend(_) | BoltError::InvalidBucket => wire::ReadFailureCode::Decode,
        BoltError::InvalidOptions => wire::ReadFailureCode::InvalidOptions,
        BoltError::FileLimit => wire::ReadFailureCode::InputLimit,
        BoltError::EntryLimit => wire::ReadFailureCode::EntryLimit,
        BoltError::DepthLimit => wire::ReadFailureCode::DepthLimit,
        BoltError::OutputLimit => wire::ReadFailureCode::OutputLimit,
    })
}

fn project(report: BoltReadReport) -> wire::ReadReport {
    wire::ReadReport {
        metadata: Some(wire::ReadMetadata {
            page_size: report.metadata.page_size,
            txid: report.metadata.txid,
            metadata_checksum_verified: report.metadata.metadata_checksum_verified,
        }),
        visited_entries: report.visited_entries,
        visited_buckets: report.visited_buckets,
        missing_bucket: report.missing_bucket.map(|index| index as u32),
        entries: report
            .entries
            .into_iter()
            .map(|entry| wire::ReadEntry {
                bucket_path: entry.bucket_path,
                key: entry.key,
                value_length: entry.value_length,
                value: entry.value,
                is_bucket: entry.is_bucket,
            })
            .collect(),
    }
}
