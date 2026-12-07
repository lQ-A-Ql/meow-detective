use super::BoltReadError;
use containers_bolt::{BoltEntry, BoltReadReport, BoltWorkerInput};

pub(super) fn report(
    request: &BoltWorkerInput,
    report: &BoltReadReport,
) -> Result<(), BoltReadError> {
    let options = &request.options;
    if !report.metadata.metadata_checksum_verified
        || !report.metadata.page_size.is_power_of_two()
        || !(512..=65_536).contains(&report.metadata.page_size)
        || report.visited_entries > options.max_entries as u64
        || report.visited_buckets > report.visited_entries
        || report.entries.len() as u64 > report.visited_entries
        || report
            .missing_bucket
            .is_some_and(|index| index >= options.prefix.len())
    {
        return Err(BoltReadError::InvalidResponse);
    }
    for entry in &report.entries {
        let depth = if entry.is_bucket {
            options.bucket_parent_depth
        } else {
            options.parent_depth
        };
        if entry.bucket_path.len() > options.max_depth
            || !entry.bucket_path.starts_with(&options.prefix)
            || depth.is_some_and(|depth| entry.bucket_path.len() != options.prefix.len() + depth)
            || (entry.is_bucket
                && (!options.include_buckets
                    || entry.value.is_some()
                    || entry.value_length.is_some()))
            || (!entry.is_bucket && entry.value_length.is_none())
            || (!entry.is_bucket && !entry.bucket_path.ends_with(&options.parent_suffix))
            || (!entry.is_bucket
                && !options.record_keys.is_empty()
                && !options.record_keys.contains(&entry.key))
            || (entry.value.is_some() && !options.value_keys.contains(&entry.key))
            || entry
                .value
                .as_ref()
                .is_some_and(|value| Some(value.len() as u64) != entry.value_length)
        {
            return Err(BoltReadError::InvalidResponse);
        }
    }
    Ok(())
}

pub(super) fn retained_bytes(report: &BoltReadReport) -> u64 {
    let mut bytes = std::mem::size_of_val(report) as u64
        + (report.entries.capacity() * std::mem::size_of::<BoltEntry>()) as u64;
    for entry in &report.entries {
        bytes += entry.key.capacity() as u64
            + entry.value.as_ref().map_or(0, |value| value.capacity()) as u64;
        bytes += (entry.bucket_path.capacity() * std::mem::size_of::<Vec<u8>>()) as u64;
        bytes += entry
            .bucket_path
            .iter()
            .map(|part| part.capacity() as u64)
            .sum::<u64>();
    }
    bytes
}
