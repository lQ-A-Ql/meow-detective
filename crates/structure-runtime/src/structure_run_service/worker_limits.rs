use domain::structure::StructureSubmission;

pub(super) fn import_workers(submission: &StructureSubmission) -> usize {
    submission
        .import_options
        .as_ref()
        .and_then(|options| options.max_import_workers)
        .unwrap_or(submission.resource_policy.cpu)
        .min(submission.resource_policy.cpu) as usize
}
