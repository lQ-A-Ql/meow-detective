use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{ByteRange, ReadOperationPlan},
    DataSourceKind,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use source_kernel::source_runtime::read_scope::SourceReadScope;
use source_kernel::source_runtime::verification::{ValidatedReceipt, VerificationBatch};

use super::{RegisteredAccessRequest, TargetAccessError, TargetAccessPlan};
use crate::structure_access::read_operations::selected::{
    self, PreparedReadPlan, RegisteredPreparedPlan,
};

pub fn plan_registered_access_with_plan(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    selected: &ReadOperationPlan,
    cancel: &AtomicBool,
) -> Result<TargetAccessPlan, TargetAccessError> {
    plan(conn, root, request, Some(selected), cancel)
}

#[allow(clippy::too_many_arguments)]
pub fn verify_registered_access_with_plan(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    selected: &ReadOperationPlan,
    batch: &VerificationBatch,
    adapter_version: &str,
    expected_sha256: Option<&str>,
    fresh: bool,
    cancel: &AtomicBool,
) -> Result<Arc<ValidatedReceipt>, TargetAccessError> {
    verify(
        conn,
        root,
        request,
        Some(selected),
        batch,
        adapter_version,
        expected_sha256,
        fresh,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn verify_registered_access_with_prepared(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    prepared: RegisteredPreparedPlan,
    batch: &VerificationBatch,
    adapter_version: &str,
    expected_sha256: Option<&str>,
    fresh: bool,
    cancel: &AtomicBool,
) -> Result<Arc<ValidatedReceipt>, TargetAccessError> {
    source_kernel::source_runtime::range_view::check_active(
        cancel,
        request.demand.deadline_unix_ms,
    )?;
    let source = &request.demand.source_revision;
    if prepared.prepared().source != *source {
        return Err(TargetAccessError::UnsupportedTarget);
    }
    let ranges = request.demand.ranges.ranges();
    let start = ranges.first().map_or(0, |range| range.start());
    let end = ranges.last().map_or(0, |range| range.end());
    let range = ByteRange::new(start, end - start).map_err(std::io::Error::other)?;
    let plan = prepared.prepared().plan.clone();
    let root_node = plan
        .operations
        .iter()
        .find(|node| node.id == plan.root_operation_id)
        .ok_or(TargetAccessError::UnsupportedTarget)?;
    if root_node.output_range != range {
        return Err(TargetAccessError::UnsupportedTarget);
    }
    let scope = prepared.prepared().scope().clone();
    let open_scope = scope.clone();
    let prepared = prepared.into_prepared();
    super::verify_registered_access_in_scope(
        conn,
        root,
        &request,
        scope,
        Some(&plan),
        batch,
        adapter_version,
        expected_sha256,
        fresh,
        cancel,
        || super::open_reader(conn, root, &request, cancel, &open_scope, Some(prepared)),
    )
}

pub(super) fn plan(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    selected: Option<&ReadOperationPlan>,
    cancel: &AtomicBool,
) -> Result<TargetAccessPlan, TargetAccessError> {
    plan_with_content(conn, root, request, selected, None, cancel)
}

pub(super) fn plan_with_content(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    selected: Option<&ReadOperationPlan>,
    content: Option<super::PreparedContent>,
    cancel: &AtomicBool,
) -> Result<TargetAccessPlan, TargetAccessError> {
    crate::structure_access::plan::check_cancel(cancel)?;
    source_kernel::source_runtime::range_view::check_active(
        cancel,
        request.demand.deadline_unix_ms,
    )?;
    let scope = super::acquire_registered_scope(conn, root, &request.demand.source_revision)?;
    super::validate_target(conn, root, &request)?;
    let prepared = prepare(
        conn,
        root,
        scope.clone(),
        &request,
        selected,
        content,
        cancel,
    )?;
    let selected_plan = prepared.as_ref().map(|prepared| prepared.plan.clone());
    let reader = scope.wrap(super::open_reader(
        conn, root, &request, cancel, &scope, prepared,
    )?)?;
    Ok(TargetAccessPlan {
        demand: request.demand,
        reader,
        selected_plan,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn verify(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    selected: Option<&ReadOperationPlan>,
    batch: &VerificationBatch,
    adapter_version: &str,
    expected_sha256: Option<&str>,
    fresh: bool,
    cancel: &AtomicBool,
) -> Result<Arc<ValidatedReceipt>, TargetAccessError> {
    crate::structure_access::plan::check_cancel(cancel)?;
    source_kernel::source_runtime::range_view::check_active(
        cancel,
        request.demand.deadline_unix_ms,
    )?;
    let scope = super::acquire_registered_scope(conn, root, &request.demand.source_revision)?;
    verify_registered_access_with_scope(
        conn,
        root,
        request,
        selected,
        scope,
        batch,
        adapter_version,
        expected_sha256,
        fresh,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn verify_registered_access_with_scope(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    selected: Option<&ReadOperationPlan>,
    scope: SourceReadScope,
    batch: &VerificationBatch,
    adapter_version: &str,
    expected_sha256: Option<&str>,
    fresh: bool,
    cancel: &AtomicBool,
) -> Result<Arc<ValidatedReceipt>, TargetAccessError> {
    source_kernel::source_runtime::range_view::check_active(
        cancel,
        request.demand.deadline_unix_ms,
    )?;
    let open_scope = scope.clone();
    super::validate_target(conn, root, &request)?;
    let prepared = prepare(conn, root, scope.clone(), &request, selected, None, cancel)?;
    let selected_plan = prepared.as_ref().map(|prepared| prepared.plan.clone());
    super::verify_registered_access_in_scope(
        conn,
        root,
        &request,
        scope,
        selected_plan.as_deref(),
        batch,
        adapter_version,
        expected_sha256,
        fresh,
        cancel,
        || super::open_reader(conn, root, &request, cancel, &open_scope, prepared),
    )
}

fn prepare(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    scope: SourceReadScope,
    request: &RegisteredAccessRequest,
    selected: Option<&ReadOperationPlan>,
    content: Option<super::PreparedContent>,
    cancel: &AtomicBool,
) -> Result<Option<PreparedReadPlan>, TargetAccessError> {
    let kind = DataSourceRepo::new(conn).source_kind(&domain::DataSourceId(
        request.demand.source_revision.source_id.clone(),
    ))?;
    let observed_file = request.file_id.is_some() && kind == DataSourceKind::BtrfsPool;
    if !observed_file
        && (request.file_id.is_some()
            || !matches!(
                kind,
                DataSourceKind::Raw
                    | DataSourceKind::E01
                    | DataSourceKind::MdRaid
                    | DataSourceKind::LvmLogicalVolume
                    | DataSourceKind::CephRbd
            ))
    {
        return match selected {
            Some(_) => Err(TargetAccessError::UnsupportedTarget),
            None => Ok(None),
        };
    }
    let ranges = request.demand.ranges.ranges();
    let start = ranges.first().map_or(0, |range| range.start());
    let end = ranges.last().map_or(0, |range| range.end());
    let range = ByteRange::new(start, end - start).map_err(std::io::Error::other)?;
    if observed_file {
        let prepared = selected::observed(
            conn,
            scope,
            &request.demand.source_revision,
            range,
            &request.demand.target_fingerprint,
        )
        .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?;
        if selected.is_some_and(|plan| *plan != *prepared.plan) {
            return Err(TargetAccessError::UnsupportedTarget);
        }
        return Ok(Some(prepared));
    }
    let prepared = match selected {
        Some(plan) => {
            let root_node = plan
                .operations
                .iter()
                .find(|node| node.id == plan.root_operation_id)
                .ok_or(TargetAccessError::UnsupportedTarget)?;
            if root_node.output_range != range {
                return Err(TargetAccessError::UnsupportedTarget);
            }
            selected::accept(
                conn,
                root,
                scope,
                &request.demand.source_revision,
                plan,
                content,
                cancel,
            )
        }
        None => selected::prepare(
            conn,
            root,
            scope,
            &request.demand.source_revision,
            range,
            content,
            cancel,
        ),
    }
    .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?;
    Ok(Some(prepared))
}
