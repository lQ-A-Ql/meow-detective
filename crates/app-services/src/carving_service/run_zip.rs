use domain::CaseId;
use rusqlite::Connection;
use std::{path::Path, sync::atomic::AtomicBool};
use transport::{
    dto::{CarvingSummaryDto, ZipCarvingRequestDto},
    CommandError,
};

pub fn run_zip_carving(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    request: &ZipCarvingRequestDto,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<CarvingSummaryDto, CommandError> {
    super::run::execute(
        conn,
        root,
        case,
        super::access::CarvingRange {
            source_id: &request.data_source_id,
            offset: request.offset.as_deref(),
            length: request.length.as_deref(),
        },
        super::run::Format::Zip,
        cancel,
        progress,
    )
}
