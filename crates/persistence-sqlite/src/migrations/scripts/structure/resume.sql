CREATE TABLE structure_run_resume_requests (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    client_request_key TEXT NOT NULL CHECK(length(trim(client_request_key)) BETWEEN 1 AND 512),
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    request_kind TEXT NOT NULL DEFAULT 'execution' CHECK (request_kind IN ('execution','publication')),
    PRIMARY KEY(case_id,run_id,client_request_key),
    FOREIGN KEY(case_id,run_id,attempt_id,owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE
);
