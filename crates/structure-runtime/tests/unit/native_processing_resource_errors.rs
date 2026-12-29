use super::*;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

#[test]
fn exhausted_processing_resources_retain_admission_semantics_through_analysis_errors() {
    let pool = ResourcePool::new(Resources {
        bytes: 1,
        ..Default::default()
    });
    let _permit = pool
        .try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let busy = pool
        .try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .err()
        .unwrap();
    assert!(matches!(busy, ResourceError::Busy));
    for error in [
        NativeProcessingError::Resource(busy),
        NativeProcessingError::Analysis(analysis_core::analysis_service::AnalysisServiceError::Io(
            busy.into_io(),
        )),
    ] {
        assert!(super::super::super::proof_state::is_admission_busy(
            &processing_error(error)
        ));
    }
}

#[test]
fn wrapped_runtime_admission_error_remains_retryable() {
    use crate::structure_runtime::{
        proof_state::is_admission_busy, run_resources::RunResourceError, RuntimeError,
    };
    let admission = RuntimeError::from(RunResourceError::from(ResourceError::Busy));
    let wrapped = RuntimeError::from(std::io::Error::other(std::io::Error::other(admission)));
    assert!(is_admission_busy(&wrapped));
    assert!(!is_admission_busy(&RuntimeError::from(
        std::io::Error::from(std::io::ErrorKind::WouldBlock)
    )));
}

#[test]
fn processing_error_maps_typed_busy_and_sanitizes_terminal_io_warning() {
    use crate::structure_runtime::run_resources::RunResourceError;
    use crate::structure_runtime::RuntimeError;
    use domain::structure::TargetFailure;

    let mapped = processing_error(NativeProcessingError::Analysis(
        analysis_core::analysis_service::AnalysisServiceError::Io(ResourceError::Busy.into_io()),
    ));
    assert!(matches!(
        mapped,
        RuntimeError::Resources(RunResourceError::Admission(ResourceError::Busy))
    ));

    let secret_path = "C:\\secret-evidence\\disk01.e01";
    let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let subscriber = WarnCapture(events.clone());
    let terminal = tracing::subscriber::with_default(subscriber, || {
        processing_error(NativeProcessingError::Io(std::io::Error::other(
            secret_path,
        )))
    });
    assert!(matches!(
        terminal,
        RuntimeError::Target(TargetFailure::IoUnavailable) | RuntimeError::Io(_)
    ));
    let search_events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let search_subscriber = WarnCapture(search_events.clone());
    let search_terminal = tracing::subscriber::with_default(search_subscriber, || {
        processing_error(NativeProcessingError::Search(
            import_core::processing::ImportAnalysisError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                secret_path,
            )),
        ))
    });
    assert!(matches!(
        search_terminal,
        RuntimeError::Target(TargetFailure::IoUnavailable)
    ));
    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert!(!recorded[0].contains("secret-evidence"));
    assert!(!recorded[0].contains("disk01.e01"));
    assert!(recorded[0].contains("has_resource_error=false"));
    assert!(recorded[0].contains("is_busy=false"));
    assert!(recorded[0].contains("variant=\"io\""));
    assert!(recorded[0].contains("io_kind=Some(Other)"));
    let search_recorded = search_events.lock().unwrap();
    assert_eq!(search_recorded.len(), 1);
    assert!(!search_recorded[0].contains("secret-evidence"));
    assert!(!search_recorded[0].contains("disk01.e01"));
    assert!(search_recorded[0].contains("variant=\"search.io\""));
    assert!(search_recorded[0].contains("io_kind=Some(PermissionDenied)"));
}

struct WarnCapture(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl tracing::Subscriber for WarnCapture {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Formatter(String);
        impl tracing::field::Visit for Formatter {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!("{}={value:?} ", field.name()));
            }
        }
        let mut visitor = Formatter(String::new());
        event.record(&mut visitor);
        self.0.lock().unwrap().push(visitor.0);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}
