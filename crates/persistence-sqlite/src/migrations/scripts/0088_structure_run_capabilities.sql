CREATE TABLE structure_run_capabilities (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    capability_id TEXT NOT NULL,
    work_key TEXT NOT NULL,
    checkpoint_id TEXT NOT NULL,
    event_sequence INTEGER NOT NULL CHECK(event_sequence > 0),
    scope_id TEXT NOT NULL,
    view_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    capability_json TEXT NOT NULL CHECK(json_valid(capability_json)),
    PRIMARY KEY(case_id, run_id, attempt_id, capability_id),
    FOREIGN KEY(case_id, run_id, attempt_id, work_key, checkpoint_id)
        REFERENCES structure_run_activity_checkpoints
            (case_id, run_id, attempt_id, work_key, checkpoint_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_capabilities_view
    ON structure_run_capabilities(case_id, run_id, attempt_id, view_id, kind, capability_id);

CREATE TABLE structure_run_capability_roles (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    native_role TEXT NOT NULL,
    capability_id TEXT NOT NULL,
    PRIMARY KEY(case_id, run_id, attempt_id, scope_id, kind, native_role, capability_id),
    FOREIGN KEY(case_id, run_id, attempt_id, capability_id)
        REFERENCES structure_run_capabilities(case_id, run_id, attempt_id, capability_id)
        ON DELETE CASCADE
);

INSERT OR IGNORE INTO structure_run_capabilities
    (case_id, run_id, attempt_id, capability_id, work_key, checkpoint_id, event_sequence,
     scope_id, view_id, kind, capability_json)
SELECT checkpoint.case_id, checkpoint.run_id, checkpoint.attempt_id,
    json_extract(entry.value, '$.capability.id'), checkpoint.work_key,
    checkpoint.checkpoint_id, checkpoint.event_sequence,
    json_extract(entry.value, '$.scopeId'), json_extract(entry.value, '$.capability.viewId'),
    json_extract(entry.value, '$.capability.kind'), json(entry.value)
FROM structure_run_activity_checkpoints AS checkpoint
JOIN structure_run_activity_links AS link ON link.case_id=checkpoint.case_id
    AND link.run_id=checkpoint.run_id AND link.attempt_id=checkpoint.attempt_id
    AND link.work_key=checkpoint.work_key
JOIN structure_activities AS activity ON activity.case_id=link.case_id
    AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
    AND activity.state='succeeded' AND activity.output_receipt=checkpoint.checkpoint_id
JOIN json_each(checkpoint.checkpoint_json, '$.capabilities') AS entry
ORDER BY checkpoint.event_sequence;

INSERT INTO structure_run_capability_roles
    (case_id, run_id, attempt_id, scope_id, kind, native_role, capability_id)
SELECT capability.case_id, capability.run_id, capability.attempt_id,
    capability.scope_id, capability.kind, role.value, capability.capability_id
FROM structure_run_capabilities AS capability
JOIN json_each(capability.capability_json, '$.nativeRoles') AS role;

CREATE TABLE structure_run_binding_progress (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    operation_id TEXT NOT NULL,
    anchor_id TEXT NOT NULL,
    next_position INTEGER NOT NULL CHECK(next_position >= 0),
    complete INTEGER NOT NULL CHECK(complete IN (0,1)),
    PRIMARY KEY(case_id, run_id, attempt_id, adapter_id, operation_id, anchor_id),
    FOREIGN KEY(case_id, run_id, attempt_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id) ON DELETE CASCADE
);
