//! Case-store setup for timeline query regression tests.

use crate::session::write_conn;
use crate::{CaseWriteAccess, DbResult};

pub fn mark_timeline_sources_ready_linux(access: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).execute(
        "UPDATE data_sources SET import_state='ready', platform='linux'",
        [],
    )?;
    Ok(())
}
