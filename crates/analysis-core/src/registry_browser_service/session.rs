use super::{
    registry::touch, RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry,
};
use artifacts_windows::registry::browser::{BrowserKey, HiveSnapshot};
use domain::registry_browser::{RegistryBrowserSource, RegistryHiveCloseRequest};
use std::{collections::HashMap, time::Instant};

pub(super) struct Session {
    pub file_ref: domain::evidence_lineage::EvidenceRef,
    pub read_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    pub source: RegistryBrowserSource,
    pub hive: HiveSnapshot,
    pub last_used: Instant,
    pub keys: HashMap<String, BrowserKey>,
    pub values: HashMap<String, (u32, u32)>,
    pub cursors: HashMap<String, (String, usize)>,
    pub metadata_bytes: usize,
}
impl Session {
    pub(super) fn new(
        hive: HiveSnapshot,
        source: RegistryBrowserSource,
        file_ref: domain::evidence_lineage::EvidenceRef,
        read_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    ) -> Self {
        Self {
            file_ref,
            read_scope,
            source,
            hive,
            last_used: Instant::now(),
            keys: HashMap::new(),
            values: HashMap::new(),
            cursors: HashMap::new(),
            metadata_bytes: 0,
        }
    }

    pub(super) fn issue_value(
        &mut self,
        key: u32,
        offset: u32,
    ) -> Result<String, RegistryBrowserError> {
        if let Some((id, _)) = self
            .values
            .iter()
            .find(|(_, value)| **value == (key, offset))
        {
            return Ok(id.clone());
        }
        if self.values.len() >= 16384 {
            return Err(RegistryBrowserError::Busy);
        }
        self.charge(256)?;
        let id = uuid::Uuid::new_v4().to_string();
        self.values.insert(id.clone(), (key, offset));
        Ok(id)
    }
    pub fn issue_key(&mut self, key: BrowserKey) -> Result<String, RegistryBrowserError> {
        if let Some((id, _)) = self
            .keys
            .iter()
            .find(|(_, known)| known.offset == key.offset && known.path == key.path)
        {
            return Ok(id.clone());
        }
        if self.keys.len() >= 16_384 {
            return Err(RegistryBrowserError::Busy);
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.charge(key.path.len() + key.name.len() + 512)?;
        self.keys.insert(id.clone(), key);
        Ok(id)
    }
    pub fn key(&self, id: &str) -> Result<BrowserKey, RegistryBrowserError> {
        self.keys
            .get(id)
            .cloned()
            .ok_or(RegistryBrowserError::InvalidRequest)
    }
    pub fn start(&self, cursor: Option<&str>, scope: &str) -> Result<usize, RegistryBrowserError> {
        match cursor {
            None => Ok(0),
            Some(cursor) => self
                .cursors
                .get(cursor)
                .filter(|(key, _)| key == scope)
                .map(|(_, at)| *at)
                .ok_or(RegistryBrowserError::InvalidRequest),
        }
    }
    pub fn cursor(
        &mut self,
        next: Option<usize>,
        scope: String,
    ) -> Result<Option<String>, RegistryBrowserError> {
        let Some(at) = next else { return Ok(None) };
        if let Some((id, _)) = self
            .cursors
            .iter()
            .find(|(_, value)| **value == (scope.clone(), at))
        {
            return Ok(Some(id.clone()));
        }
        if self.cursors.len() >= 4096 {
            return Err(RegistryBrowserError::Busy);
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.charge(scope.len() + 256)?;
        self.cursors.insert(id.clone(), (scope, at));
        Ok(Some(id))
    }
    pub fn charge(&mut self, bytes: usize) -> Result<(), RegistryBrowserError> {
        if self.metadata_bytes.saturating_add(bytes) > super::registry::METADATA_BUDGET {
            return Err(RegistryBrowserError::Busy);
        }
        self.metadata_bytes += bytes;
        Ok(())
    }
}
pub(super) fn with_session<T>(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    id: &str,
    operation: impl FnOnce(&mut Session) -> Result<T, RegistryBrowserError>,
) -> Result<T, RegistryBrowserError> {
    let mut state = registry.lock()?;
    if state
        .sessions
        .get(id)
        .is_some_and(|session| session.source.case_id != ctx.case_id.0)
    {
        return Err(RegistryBrowserError::ExpiredSession);
    }
    let result = (|| {
        let session = state
            .sessions
            .get_mut(id)
            .ok_or(RegistryBrowserError::ExpiredSession)?;
        validate(session, ctx)?;
        touch(session);
        let result = operation(session)?;
        validate(session, ctx)?;
        Ok(result)
    })();
    if matches!(
        result,
        Err(RegistryBrowserError::ExpiredSession | RegistryBrowserError::SourceUnavailable)
    ) {
        state.sessions.remove(id);
    }
    result
}

fn validate(
    session: &Session,
    ctx: &RegistryBrowserContext<'_>,
) -> Result<(), RegistryBrowserError> {
    session
        .read_scope
        .validate_cached()
        .map_err(|_| RegistryBrowserError::ExpiredSession)?;
    let source = domain::DataSourceId(session.source.data_source_id.clone());
    ctx.validate_source(&source)?;
    if ctx.fingerprint(&session.read_scope)? != session.source.input_fingerprint {
        return Err(RegistryBrowserError::ExpiredSession);
    }
    Ok(())
}
pub fn close_hive(
    registry: &RegistryBrowserRegistry,
    case_id: &str,
    request: RegistryHiveCloseRequest,
) -> Result<(), RegistryBrowserError> {
    let mut state = registry.lock()?;
    if state
        .sessions
        .get(&request.session_id)
        .is_some_and(|s| s.source.case_id != case_id)
    {
        return Err(RegistryBrowserError::ExpiredSession);
    }
    state.sessions.remove(&request.session_id);
    Ok(())
}

pub fn source_for_session(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    id: &str,
) -> Result<RegistryBrowserSource, RegistryBrowserError> {
    with_session(registry, ctx, id, |session| Ok(session.source.clone()))
}

pub fn task_input_for_session(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    id: &str,
) -> Result<
    (
        domain::evidence_task::RegistrySessionInput,
        source_kernel::source_runtime::read_scope::SourceReadScope,
    ),
    RegistryBrowserError,
> {
    with_session(registry, ctx, id, |session| {
        Ok((
            domain::evidence_task::RegistrySessionInput {
                file_ref: session.file_ref.clone(),
                session_id: id.into(),
                source_fingerprint: session.source.input_fingerprint.clone(),
            },
            session.read_scope.clone(),
        ))
    })
}

#[cfg(test)]
#[path = "../../tests/unit/registry_browser/session.rs"]
mod tests;
