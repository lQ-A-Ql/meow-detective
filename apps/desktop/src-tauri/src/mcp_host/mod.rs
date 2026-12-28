//! Application-owned loopback MCP server and desktop access to its tools.
mod admission;
mod audit;
mod context;
mod execution;
mod execution_context;
mod handler;
mod invocation;
pub(crate) mod recovery;
mod runtime;
mod settings;

pub(crate) use execution_context::HostContext;
pub use runtime::McpHostRuntime;

pub async fn call_tool(
    state: crate::state::AppState,
    request: domain::mcp::ToolCallRequest,
) -> Result<serde_json::Value, transport::CommandError> {
    execution::call_tool_as(
        state,
        request,
        None,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
}

#[derive(Debug, thiserror::Error)]
pub enum McpHostError {
    #[error("本机 MCP 状态不可用")]
    State,
    #[error("无法监听本机 MCP 端口 3001，请检查端口是否被占用")]
    Bind(#[source] std::io::Error),
    #[error("无法保存或读取本机 MCP 配置")]
    Io(#[from] std::io::Error),
    #[error("本机 MCP 配置格式无效")]
    Json(#[from] serde_json::Error),
    #[error("本机 MCP 配置字段无效")]
    ProtoJson(#[from] transport::proto_json::ProtoJsonError),
    #[error("本机 MCP 配置超过大小限制")]
    SettingsTooLarge,
    #[error("本机 MCP 工具配置无效")]
    Policy(#[from] mcp_adapter::McpHostServiceError),
}

impl domain::error::ServiceErrorCategory for McpHostError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Bind(_) | Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::Json(_) | Self::ProtoJson(_) | Self::Policy(_) | Self::SettingsTooLarge => {
                domain::error::ErrorCategory::Validation
            }
            Self::State => domain::error::ErrorCategory::Internal,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_host/mod.rs"]
mod tests;
