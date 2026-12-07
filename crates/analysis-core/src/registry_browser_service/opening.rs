use super::{
    io::read_snapshot,
    mapping,
    registry::{MAX_HIVE_BYTES, TTL},
    session::Session,
    RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry,
};
use artifacts_windows::registry::browser::HiveSnapshot;
use domain::registry_browser::*;
use persistence_source::repositories::file_repo::FileRepo;
use std::{collections::HashMap, sync::Arc, time::Instant};

pub fn open_hive(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistryHiveOpenRequest,
) -> Result<RegistryHiveSession, RegistryBrowserError> {
    let (global, scope) = evidence_access::file_service::resolve_catalog_file_reference(
        ctx.case_conn,
        ctx.case_root,
        ctx.case_id,
        &request.file_ref,
    )
    .map_err(opening_error)?;
    ctx.validate_source(&global.data_source_id)?;
    let conn = ctx.source(&global.data_source_id)?;
    let entry = ctx.file(&conn, &global.local_id)?;
    let mut descriptor = descriptor(&entry, &global.data_source_id, &request.file_ref)?;
    let companions = FileRepo::new(&conn)
        .registry_log_companions(&global.data_source_id, &entry.path)
        .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let has_logs = !companions.is_empty();
    let mut logs = super::companion_logs::sources(companions, &entry.name);
    let read_scope = match request.view {
        RegistryHiveView::Base => super::opening_input::bind(ctx, &conn, &global, scope, &mut []),
        RegistryHiveView::Recovered => {
            super::opening_input::bind(ctx, &conn, &global, scope, &mut logs)
        }
    }?;
    let fingerprint = ctx.fingerprint(&read_scope)?;
    let mut state = registry.lock()?;
    let mut context = evidence_access::file_service::SourceReadContext::new(
        &conn,
        ctx.case_conn,
        ctx.case_root,
        ctx.case_id,
        &global.data_source_id,
    )
    .with_bitlocker_runtime(ctx.bitlocker.clone())
    .with_read_scope(read_scope.clone())
    .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let handle =
        evidence_access::file_service::open_file_handle_real(&mut context, &global.local_id.0)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    if handle.size > MAX_HIVE_BYTES as u64 {
        return Err(artifacts_windows::registry::browser::BrowserError::Limit.into());
    }
    // Reserve the full source and bitmap before reading any payload.
    state.reserve(
        handle.size as usize
            + (handle.size as usize).div_ceil(64)
            + super::registry::METADATA_BUDGET,
    )?;
    let (hive, recovery) = load_view(
        &mut state,
        &mut context,
        &entry,
        handle.size as usize,
        &request.view,
        logs,
    )?;
    if ctx.fingerprint(&read_scope)? != fingerprint {
        return Err(RegistryBrowserError::ExpiredSession);
    }
    let diagnostics = hive_diagnostics(&hive, has_logs);
    read_scope
        .validate_full()
        .map_err(|_| RegistryBrowserError::ExpiredSession)?;
    let root = hive.root_key()?;
    descriptor.read_state = RegistryHiveReadState::Readable;
    descriptor.byte_length = handle.size;
    let source = RegistryBrowserSource {
        case_id: ctx.case_id.0.clone(),
        data_source_id: global.data_source_id.0.clone(),
        file_id: global.encode().0,
        source_revision: read_scope.source().clone(),
        input_fingerprint: fingerprint,
        view: request.view,
    };
    let mut result = register_session(
        &mut state,
        hive,
        source,
        descriptor,
        root,
        diagnostics,
        request.file_ref,
        read_scope,
    )?;
    result.recovery = recovery;
    if result.recovery.is_some() {
        result.diagnostics.retain(|d| {
            d.code != "baseHiveOnly"
                && d.code != "dirtyHive"
                && d.code != "transactionLogsAvailable"
        });
    }
    Ok(result)
}

fn opening_error(error: evidence_access::file_service::FileServiceError) -> RegistryBrowserError {
    use evidence_access::file_service::FileServiceError;
    match error {
        FileServiceError::Binding(_) => RegistryBrowserError::ExpiredSession,
        FileServiceError::InvalidInput(_) | FileServiceError::Security(_) => {
            RegistryBrowserError::InvalidRequest
        }
        _ => RegistryBrowserError::SourceUnavailable,
    }
}

fn descriptor(
    entry: &domain::FileEntry,
    source: &domain::DataSourceId,
    reference: &domain::evidence_lineage::EvidenceRef,
) -> Result<RegistryHiveDescriptor, RegistryBrowserError> {
    if entry.data_source_id != *source || entry.entry_type != domain::EntryType::File {
        return Err(RegistryBrowserError::InvalidRequest);
    }
    if entry.deleted {
        return Err(RegistryBrowserError::DeletedHive);
    }
    if entry.encrypted {
        return Err(RegistryBrowserError::LockedHive);
    }
    mapping::descriptor(
        entry,
        reference
            .generation()
            .ok_or(RegistryBrowserError::InvalidRequest)?,
    )
}

type HiveViewLoad = (HiveSnapshot, Option<RegistryRecovery>);

fn load_view(
    state: &mut super::registry::RegistryState,
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    entry: &domain::FileEntry,
    size: usize,
    view: &RegistryHiveView,
    logs: Vec<super::companion_logs::LogSource>,
) -> Result<HiveViewLoad, RegistryBrowserError> {
    match view {
        RegistryHiveView::Base => {
            let bytes = read_snapshot(context, &entry.id, size, size)?;
            state.reads += 1;
            Ok((HiveSnapshot::open(Arc::new(bytes))?, None))
        }
        RegistryHiveView::Recovered => {
            let (hive, recovery) = super::recovered_view::load(state, context, entry, size, logs)?;
            Ok((hive, Some(recovery)))
        }
    }
}
fn hive_diagnostics(hive: &HiveSnapshot, logs: bool) -> Vec<RegistryBrowserDiagnostic> {
    let mut diagnostics = vec![mapping::diagnostic("baseHiveOnly", None)];
    if hive.is_dirty() {
        diagnostics.push(mapping::diagnostic("dirtyHive", None));
    }
    if hive.is_partial() {
        diagnostics.push(mapping::diagnostic("partialHive", None));
    }
    if logs {
        diagnostics.push(mapping::diagnostic("transactionLogsAvailable", None));
    }
    diagnostics
}
fn register_session(
    state: &mut super::registry::RegistryState,
    hive: HiveSnapshot,
    source: RegistryBrowserSource,
    descriptor: RegistryHiveDescriptor,
    root: artifacts_windows::registry::browser::BrowserKey,
    diagnostics: Vec<RegistryBrowserDiagnostic>,
    file_ref: domain::evidence_lineage::EvidenceRef,
    read_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<RegistryHiveSession, RegistryBrowserError> {
    let mut session = Session {
        file_ref: file_ref.clone(),
        read_scope,
        source: source.clone(),
        hive,
        last_used: Instant::now(),
        keys: HashMap::new(),
        values: HashMap::new(),
        cursors: HashMap::new(),
        metadata_bytes: 0,
    };
    let root_id = session.issue_key(root.clone())?;
    let id = uuid::Uuid::new_v4().to_string();
    state.sessions.insert(id.clone(), session);
    Ok(RegistryHiveSession {
        file_ref,
        session_id: id,
        source,
        hive: descriptor,
        root_key: mapping::key(&root, root_id),
        expires_at: (chrono::Utc::now() + chrono::Duration::seconds(TTL.as_secs() as i64))
            .to_rfc3339(),
        diagnostics,
        recovery: None,
    })
}
