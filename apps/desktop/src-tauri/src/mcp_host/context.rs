use crate::state::AppState;
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use rmcp::{
    service::{RequestContext, RoleServer},
    ErrorData,
};

#[derive(Clone)]
pub(super) struct CaseContext {
    pub case_id: String,
    pub session_id: String,
}

pub(super) async fn bind_case(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let case = {
        let active = state.active_case.lock().expect("case state lock poisoned");
        let Some(active) = active.as_ref() else {
            tracing::info!(
                action = "mcp.http.reject",
                code = "MCP_CASE_REQUIRED",
                "MCP HTTP audit"
            );
            return StatusCode::FORBIDDEN.into_response();
        };
        CaseContext {
            case_id: active.meta.id.0.clone(),
            session_id: active.session_id.clone(),
        }
    };
    request.extensions_mut().insert(case);
    let response = next.run(request).await;
    if response.status().is_client_error() || response.status().is_server_error() {
        tracing::info!(
            action = "mcp.http.reject",
            status = response.status().as_u16(),
            code = "MCP_PROTOCOL_REJECTED",
            "MCP HTTP audit"
        );
    }
    response
}

pub(super) fn current_case(context: &RequestContext<RoleServer>) -> Result<CaseContext, ErrorData> {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<CaseContext>())
        .cloned()
        .ok_or_else(|| ErrorData::invalid_request("案件上下文不可用", None))
}
