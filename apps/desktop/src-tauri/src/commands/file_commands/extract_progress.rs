use app_services::evidence::{FileExtractionProgressPhase, FileExtractionProgressUpdate};
use tauri::AppHandle;
use transport::{
    proto::meow::events::analysis::v1::{FileExtractionPhase, FileExtractionProgress},
    CommandError,
};

use crate::events::event_bridge;
use domain::file_catalog::FileExtractionResult;

pub(super) fn emit_preparing(app: &AppHandle, operation_id: &str, file_id: &str) {
    emit(
        app,
        operation_id,
        file_id,
        FileExtractionPhase::Preparing,
        0,
        None,
    );
}

pub(super) fn emit_copy_update(
    app: &AppHandle,
    operation_id: &str,
    file_id: &str,
    update: FileExtractionProgressUpdate,
) {
    let phase = match update.phase {
        FileExtractionProgressPhase::Copying => FileExtractionPhase::Copying,
        FileExtractionProgressPhase::Finalizing => FileExtractionPhase::Finalizing,
    };
    emit(
        app,
        operation_id,
        file_id,
        phase,
        update.bytes_written,
        update.total_bytes,
    );
}

pub(super) fn emit_terminal(
    app: &AppHandle,
    operation_id: &str,
    file_id: &str,
    result: &Result<FileExtractionResult, CommandError>,
    last_bytes_written: u64,
    last_total_bytes: Option<u64>,
) {
    match result {
        Ok(extraction) => {
            let phase = if extraction.audit_persisted {
                FileExtractionPhase::Completed
            } else {
                FileExtractionPhase::CompletedWithWarning
            };
            emit(
                app,
                operation_id,
                file_id,
                phase,
                extraction.bytes_written,
                extraction.source_size,
            );
        }
        Err(_) => emit(
            app,
            operation_id,
            file_id,
            FileExtractionPhase::Failed,
            last_bytes_written,
            last_total_bytes,
        ),
    }
}

fn emit(
    app: &AppHandle,
    operation_id: &str,
    file_id: &str,
    phase: FileExtractionPhase,
    bytes_written: u64,
    total_bytes: Option<u64>,
) {
    let percent = total_bytes.map(|total| {
        if total == 0 {
            100
        } else {
            bytes_written
                .saturating_mul(100)
                .saturating_div(total)
                .min(100) as u32
        }
    });
    event_bridge::emit_file_extraction_progress(
        app,
        &FileExtractionProgress {
            operation_id: operation_id.to_string(),
            file_id: file_id.to_string(),
            phase: phase as i32,
            bytes_written,
            total_bytes,
            percent,
        },
    );
}
