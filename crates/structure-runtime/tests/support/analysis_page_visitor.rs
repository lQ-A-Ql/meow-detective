use std::{path::Path, sync::atomic::AtomicBool};

use super::runtime::AnalysisPageManifest;
use super::runtime::RuntimeError;
use domain::structure::SourceRevisionRef;
use persistence_source::analysis_results::{read_analysis_result, AnalysisResultRef};
use serde::Deserialize;
use serde_json::Value;
use source_kernel::resources::current_pool;
use source_kernel::resources::Resources;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Page {
    index: u64,
    previous: Option<AnalysisResultRef>,
    records: Vec<Value>,
}

pub fn visit_analysis_pages(
    root: &Path,
    source: &SourceRevisionRef,
    manifest: &AnalysisPageManifest,
    cancel: &AtomicBool,
    mut visit: impl FnMut(Value) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    let mut cursor = manifest.last_page.clone();
    let mut remaining = manifest.page_count;
    let mut records = 0u64;
    let _permit = current_pool()
        .try_acquire(
            Resources {
                bytes: manifest.page_bytes * 2,
                ..Default::default()
            },
            Some(cancel),
        )
        .map_err(|error| RuntimeError::Io(error.into_io()))?;
    while let Some(reference) = cursor {
        source_kernel::source_runtime::check_active(cancel, None)?;
        let stored = read_analysis_result(root, source, &reference.receipt_id)?;
        if stored.reference != reference
            || stored.receipt.source_revision != *source
            || remaining == 0
            || serde_json::to_vec(&stored.output)
                .map_err(|_| RuntimeError::InvalidOutput)?
                .len() as u64
                > manifest.page_bytes
        {
            return Err(RuntimeError::InvalidOutput);
        }
        let page: Page =
            serde_json::from_value(stored.output).map_err(|_| RuntimeError::InvalidOutput)?;
        remaining -= 1;
        if page.index != remaining
            || page.records.is_empty()
            || page.records.len() > manifest.page_rows as usize
        {
            return Err(RuntimeError::InvalidOutput);
        }
        records += page.records.len() as u64;
        for value in page.records {
            visit(value)?;
        }
        cursor = page.previous;
    }
    if remaining != 0 || records != manifest.record_count {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}
