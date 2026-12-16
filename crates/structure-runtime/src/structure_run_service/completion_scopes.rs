use crate::structure_runtime::RuntimeReport;
use source_kernel::source_runtime::SourcePublicationGuard;

pub(super) fn selected(report: &RuntimeReport) -> Vec<SourcePublicationGuard> {
    report.publication_guards.values().cloned().collect()
}
