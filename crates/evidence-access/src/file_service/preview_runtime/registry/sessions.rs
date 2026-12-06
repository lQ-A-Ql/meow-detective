use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use domain::{CaseId, DataSourceId};

use crate::file_service::{EvidenceSessionError, FileServiceError};

use super::{
    ensure_scope_token_locked, preview_scope_unavailable, scope_is_retired, PreviewRuntimeRegistry,
    PreviewScopeToken, PreviewSession, PreviewSessionLease, RegistryState, RuntimeKey,
    SessionEntry,
};

pub(super) const MAX_ENDED_SESSIONS: usize = 128;
const MAX_ENDED_SESSION_TTL: Duration = Duration::from_secs(5 * 60);

pub(super) struct EndedSession {
    handle_id: String,
    case_id: String,
    reason: EvidenceSessionError,
    ended_at: Instant,
}

impl PreviewRuntimeRegistry {
    pub fn begin_session<'a>(
        &'a self,
        case_id: &CaseId,
        data_source_id: &DataSourceId,
    ) -> Result<PreviewScopeToken<'a>, FileServiceError> {
        let key = RuntimeKey {
            case_id: case_id.0.clone(),
            data_source_id: data_source_id.0.clone(),
        };
        let mut state = self.lock_state()?;
        self.cleanup_expired_locked(&mut state);
        if scope_is_retired(&state, &key) {
            return Err(preview_scope_unavailable());
        }
        let generation = *state.generations.entry(key.clone()).or_default();
        while state.sessions.len() >= self.max_sessions {
            evict_oldest_session(&mut state);
        }
        *state.active_opens.entry(key.clone()).or_default() += 1;
        Ok(PreviewScopeToken {
            registry: self,
            key,
            generation,
        })
    }

    pub fn insert_session(
        &self,
        token: &PreviewScopeToken<'_>,
        session: PreviewSession,
    ) -> Result<String, FileServiceError> {
        if session.case_id() != token.key.case_id
            || session.data_source_id() != token.key.data_source_id
        {
            return Err(FileServiceError::security(
                "Preview session scope does not match its token",
            ));
        }
        let handle_id = format!("preview:{}", uuid::Uuid::new_v4().as_simple());
        let mut state = self.lock_state()?;
        self.cleanup_expired_locked(&mut state);
        ensure_scope_token_locked(&state, token)?;
        state.sessions.insert(
            handle_id.clone(),
            SessionEntry {
                session: Arc::new(session),
                last_used: Instant::now(),
            },
        );
        touch_session(&mut state, &handle_id);
        while state.sessions.len() > self.max_sessions {
            evict_oldest_session(&mut state);
        }
        Ok(handle_id)
    }

    pub fn get_session(
        &self,
        case_id: &str,
        handle_id: &str,
    ) -> Result<PreviewSessionLease<'_>, FileServiceError> {
        let mut state = self.lock_state()?;
        self.cleanup_expired_locked(&mut state);
        let Some(entry) = state.sessions.get(handle_id) else {
            let reason = state
                .ended_sessions
                .iter()
                .rev()
                .find(|ended| ended.handle_id == handle_id && ended.case_id == case_id)
                .map_or(EvidenceSessionError::Invalid, |ended| ended.reason);
            return Err(reason.into());
        };
        if entry.session.case_id() != case_id {
            return Err(EvidenceSessionError::Invalid.into());
        }
        let session = entry.session.clone();
        let key = RuntimeKey {
            case_id: session.case_id().to_string(),
            data_source_id: session.data_source_id().to_string(),
        };
        if scope_is_retired(&state, &key) {
            return Err(EvidenceSessionError::Invalid.into());
        }
        if let Some(entry) = state.sessions.get_mut(handle_id) {
            entry.last_used = Instant::now();
        }
        *state.active_leases.entry(key.clone()).or_default() += 1;
        touch_session(&mut state, handle_id);
        Ok(PreviewSessionLease {
            registry: self,
            key,
            session,
        })
    }

    pub fn close_session(&self, case_id: &str, handle_id: &str) -> Result<bool, FileServiceError> {
        let mut state = self.lock_state()?;
        self.cleanup_expired_locked(&mut state);
        let matches_case = state
            .sessions
            .get(handle_id)
            .is_some_and(|entry| entry.session.case_id() == case_id);
        if matches_case {
            finish_session(&mut state, handle_id, EvidenceSessionError::Closed);
        }
        Ok(matches_case)
    }

    pub(super) fn cleanup_expired_locked(&self, state: &mut RegistryState) {
        let now = Instant::now();
        let ended_ttl = self.session_ttl.min(MAX_ENDED_SESSION_TTL);
        while state
            .ended_sessions
            .front()
            .is_some_and(|ended| now.saturating_duration_since(ended.ended_at) > ended_ttl)
        {
            state.ended_sessions.pop_front();
        }
        let expired = state
            .sessions
            .iter()
            .filter(|(_, entry)| now.saturating_duration_since(entry.last_used) > self.session_ttl)
            .map(|(handle_id, _)| handle_id.clone())
            .collect::<Vec<_>>();
        for handle_id in expired {
            finish_session(state, &handle_id, EvidenceSessionError::Expired);
        }
    }
}

fn finish_session(state: &mut RegistryState, handle_id: &str, reason: EvidenceSessionError) {
    let Some(entry) = state.sessions.remove(handle_id) else {
        return;
    };
    state.session_lru.retain(|candidate| candidate != handle_id);
    state.ended_sessions.push_back(EndedSession {
        handle_id: handle_id.to_owned(),
        case_id: entry.session.case_id().to_owned(),
        reason,
        ended_at: Instant::now(),
    });
    while state.ended_sessions.len() > MAX_ENDED_SESSIONS {
        state.ended_sessions.pop_front();
    }
}

fn touch_session(state: &mut RegistryState, handle_id: &str) {
    state.session_lru.retain(|candidate| candidate != handle_id);
    state.session_lru.push_back(handle_id.to_owned());
}

fn evict_oldest_session(state: &mut RegistryState) {
    if let Some(handle_id) = state.session_lru.front().cloned() {
        finish_session(state, &handle_id, EvidenceSessionError::Expired);
    }
}
