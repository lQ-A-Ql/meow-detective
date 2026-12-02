use std::{
    path::Path,
    sync::{mpsc, Arc},
    time::Duration,
};

use domain::{structure::RunOwner, CaseId};
use import_core::native_processing_service::NativeProcessingProgress;

use super::{read_structure_run_event_page, structure_run_snapshot_signal, StructureRunEventError};

pub fn observe_structure_run<T>(
    root: &Path,
    case: &CaseId,
    owner: &RunOwner,
    observer: Option<Arc<dyn NativeProcessingProgress>>,
    execute: impl FnOnce() -> T,
) -> T {
    let Some(observer) = observer else {
        return execute();
    };
    let initial = || {
        let connection =
            persistence_sqlite::connection::open_existing_case_read_only(&root.join("app.db"))?;
        let signal = structure_run_snapshot_signal(&connection, case, owner)?;
        Ok::<_, StructureRunEventError>((connection, signal))
    };
    let (connection, signal) = match initial() {
        Ok(initial) => initial,
        Err(error) => {
            tracing::warn!(%error, "Structure run event observation could not start");
            return execute();
        }
    };
    let after = signal
        .sequence
        .parse::<u64>()
        .expect("validated event sequence");
    observer.run_changed(&signal);
    std::thread::scope(|threads| {
        let (stop, receiver) = mpsc::channel();
        let reader = threads.spawn(move || {
            if let Err(error) = observe(connection, case, owner, observer.as_ref(), receiver, after)
            {
                tracing::warn!(%error, "Structure run event observation stopped");
            }
        });
        let result = execute();
        drop(stop);
        reader.join().expect("structure run event observer");
        result
    })
}

fn observe(
    connection: rusqlite::Connection,
    case: &CaseId,
    owner: &RunOwner,
    observer: &dyn NativeProcessingProgress,
    receiver: mpsc::Receiver<()>,
    mut after: u64,
) -> Result<(), StructureRunEventError> {
    loop {
        let stopped = match receiver.recv_timeout(Duration::from_millis(200)) {
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Ok(()) => true,
        };
        loop {
            let page = read_structure_run_event_page(&connection, case, owner, after)?;
            for signal in &page.signals {
                observer.run_changed(signal);
            }
            after = page.last_sequence;
            if !page.has_more {
                break;
            }
        }
        if stopped {
            return Ok(());
        }
    }
}
