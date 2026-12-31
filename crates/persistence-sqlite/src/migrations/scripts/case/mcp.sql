CREATE TABLE mcp_task_bindings (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    case_session_id TEXT NOT NULL,
    principal_id TEXT NOT NULL,
    operation TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    arguments_blake3 TEXT NOT NULL,
    task_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY(case_id, principal_id, operation, idempotency_key)
);

CREATE INDEX idx_mcp_task_bindings_task ON mcp_task_bindings(case_id, task_id);

CREATE TABLE mcp_task_dispatch (
    task_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    started INTEGER NOT NULL DEFAULT 0 CHECK(started IN (0,1))
);
