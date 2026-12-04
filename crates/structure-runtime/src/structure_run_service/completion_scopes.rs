use crate::structure_runtime::RuntimeReport;
use source_kernel::source_runtime::publication_guard::SourcePublicationGuard;

pub(super) fn selected(report: &RuntimeReport) -> Vec<SourcePublicationGuard> {
    report
        .publication_guards
        .iter()
        .filter(|(key, _)| !report.unavailable_activities.contains_key(*key))
        .map(|(_, guard)| guard.clone())
        .collect()
}
