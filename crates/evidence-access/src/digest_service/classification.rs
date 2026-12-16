use super::{file_service::FileServiceError, DigestServiceError};
use source_kernel::source_runtime::{BindingError, SourceInvalidated};

fn changed_io(error: &std::io::Error) -> bool {
    error.get_ref().is_some_and(|cause| {
        cause.is::<SourceInvalidated>()
            || cause
                .downcast_ref::<persistence_sqlite::DbError>()
                .is_some_and(changed_database)
            || cause
                .downcast_ref::<BindingError>()
                .is_some_and(changed_binding)
    })
}

fn changed_binding(error: &BindingError) -> bool {
    match error {
        BindingError::Changed => true,
        BindingError::Scope(error) => changed_io(error),
    }
}

fn changed_database(error: &persistence_sqlite::DbError) -> bool {
    match error {
        persistence_sqlite::DbError::SourceRevisionChanged => true,
        persistence_sqlite::DbError::Io(error) => changed_io(error),
        _ => false,
    }
}

pub(super) fn file(error: FileServiceError) -> DigestServiceError {
    let changed = match &error {
        FileServiceError::Binding(error) => changed_binding(error),
        FileServiceError::Io(error) => changed_io(error),
        FileServiceError::Db(error) => changed_database(error),
        _ => false,
    };
    if changed {
        DigestServiceError::EvidenceChanged
    } else {
        DigestServiceError::File(error)
    }
}

pub(super) fn database(error: persistence_sqlite::DbError) -> DigestServiceError {
    if changed_database(&error) {
        DigestServiceError::EvidenceChanged
    } else {
        DigestServiceError::Database(error)
    }
}

pub(super) fn io(error: std::io::Error) -> DigestServiceError {
    if changed_io(&error) {
        DigestServiceError::EvidenceChanged
    } else {
        DigestServiceError::File(FileServiceError::Io(error))
    }
}
