use evidence_access::file_service::extension as extension_from_name;
use evidence_access::file_service::visibility;
use evidence_access::structure_access::MftRecord;
use persistence_source::staging::{MftFact, MftFactWriter, NtfsIndexFact, NtfsIndexWriter};
use persistence_sqlite::DbResult;

pub(super) fn stage_mft_record(
    writer: &mut MftFactWriter<'_>,
    record: &MftRecord,
) -> DbResult<(Option<u64>, String, u64)> {
    let name = if record.record_number == 5 && (record.name.is_empty() || record.name == ".") {
        "\\".to_string()
    } else {
        record.name.clone()
    };
    let parent_key = (record.record_number != 5).then_some(record.parent_ref);
    let (hidden, system) = visibility(&name, &name, record.hidden, record.system);
    let extension = (!record.is_dir)
        .then(|| extension_from_name(&record.name))
        .flatten();
    let inserted = writer.insert(&MftFact {
        record_number: record.record_number,
        parent_record: parent_key,
        sequence_number: record.sequence_number,
        name: &name,
        is_directory: record.is_dir,
        size: (!record.is_dir).then_some(record.size),
        extension: extension.as_deref(),
        deleted: record.deleted,
        hidden,
        system,
        read_only: record.read_only,
        archive: record.archive,
        encrypted: record.encrypted,
        created: record.created_at.as_ref().map(|value| value.to_rfc3339()),
        modified: record.modified_at.as_ref().map(|value| value.to_rfc3339()),
        accessed: record.accessed_at.as_ref().map(|value| value.to_rfc3339()),
        changed: record.changed_at.as_ref().map(|value| value.to_rfc3339()),
    })?;
    Ok((parent_key, name, inserted))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn insert_ntfs_index_entry(
    writer: &mut NtfsIndexWriter<'_>,
    _data_source_id: &str,
    _partition_index: usize,
    parent_ref: u64,
    mft_ref: u64,
    name: &str,
    is_dir: bool,
    size: u64,
    hidden: bool,
    system: bool,
    read_only: bool,
    archive: bool,
    encrypted: bool,
) -> DbResult<usize> {
    let (hidden, system) = visibility(name, name, hidden, system);
    let extension = (!is_dir).then(|| extension_from_name(name)).flatten();
    writer.insert(&NtfsIndexFact {
        record_number: mft_ref,
        parent_record: parent_ref,
        name,
        is_directory: is_dir,
        size: (!is_dir).then_some(size),
        extension: extension.as_deref(),
        hidden,
        system,
        read_only,
        archive,
        encrypted,
    })
}
