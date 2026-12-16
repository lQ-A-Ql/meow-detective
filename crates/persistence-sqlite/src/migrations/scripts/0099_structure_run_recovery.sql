ALTER TABLE structure_run_attempts ADD COLUMN recovery_stage TEXT
    CHECK (recovery_stage IS NULL OR recovery_stage IN ('preparation','publication'));
ALTER TABLE structure_run_attempts ADD COLUMN recovery_code TEXT
    CHECK ((recovery_code IS NULL AND recovery_stage IS NULL)
        OR (recovery_stage IS NOT NULL AND recovery_code IS NOT NULL AND recovery_code IN (
            'manifest_missing','manifest_invalid','manifest_conflict','manifest_write_unavailable',
            'result_missing','result_invalid','result_generation_changed')));

ALTER TABLE structure_run_resume_requests ADD COLUMN request_kind TEXT NOT NULL DEFAULT 'execution'
    CHECK (request_kind IN ('execution','publication'));
