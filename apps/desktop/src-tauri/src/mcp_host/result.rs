use app_services::mcp_host_service::McpHostServiceError;
use transport::CommandError;

pub(super) fn coded(mut error: CommandError, code: &str) -> CommandError {
    error.code = code.into();
    error
}

pub(super) fn tool_response(
    result: Result<serde_json::Value, McpHostServiceError>,
) -> Result<serde_json::Value, CommandError> {
    let data = match result {
        Ok(data) => data,
        Err(error) => return Err(CommandError::from_typed_service_error(error)),
    };
    let mut budget = ResultBudget {
        remaining: 1024 * 1024,
        exceeded: false,
    };
    match serde_json::to_writer(&mut budget, &data) {
        Ok(()) => Ok(data),
        Err(_) if budget.exceeded => Err(coded(
            CommandError::invalid_input(McpHostServiceError::ResultTooLarge.to_string()),
            "MCP_RESULT_TOO_LARGE",
        )),
        Err(error) => Err(CommandError::from_typed_service_error(error)),
    }
}

struct ResultBudget {
    remaining: usize,
    exceeded: bool,
}

impl std::io::Write for ResultBudget {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.remaining {
            self.exceeded = true;
            return Err(std::io::Error::other("MCP result exceeds byte limit"));
        }
        self.remaining -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_host/result.rs"]
mod tests;
