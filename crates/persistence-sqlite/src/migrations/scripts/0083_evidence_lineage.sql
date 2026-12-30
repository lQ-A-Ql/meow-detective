CREATE TABLE lineage_generation_receipts (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    receipt_key TEXT NOT NULL,
    source_id TEXT NOT NULL,
    source_revision INTEGER NOT NULL CHECK (typeof(source_revision) = 'integer' AND source_revision > 0),
    generation TEXT NOT NULL CHECK (length(trim(generation)) BETWEEN 1 AND 4096),
    receipt_kind TEXT NOT NULL CHECK (receipt_kind IN (
        'read_verification', 'snapshot_analysis', 'source_publication', 'observation_publication'
    )),
    receipt_id TEXT NOT NULL,
    reference_json TEXT NOT NULL CHECK (
        json_valid(reference_json) AND length(CAST(reference_json AS BLOB)) <= 262144
        AND COALESCE(json_extract(reference_json, '$.id') = receipt_id, 0)
        AND COALESCE(json_extract(reference_json, '$.kind') = receipt_kind, 0)
        AND COALESCE(json_extract(reference_json, '$.generation.sourceRevision.caseId') = case_id, 0)
        AND COALESCE(json_extract(reference_json, '$.generation.sourceRevision.sourceId') = source_id, 0)
        AND COALESCE(json_extract(reference_json, '$.generation.sourceRevision.revision') = source_revision, 0)
        AND COALESCE(json_extract(reference_json, '$.generation.generation') = generation, 0)
    ),
    PRIMARY KEY (case_id, receipt_key),
    UNIQUE (case_id, receipt_kind, receipt_id)
);

CREATE INDEX idx_lineage_generation_receipts_binding
    ON lineage_generation_receipts(case_id, source_id, source_revision, generation);

CREATE TABLE lineage_evidence_refs (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    ref_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'source_revision', 'observation', 'object_version', 'file', 'artifact',
        'timeline', 'finding', 'report', 'receipt', 'assertion', 'target'
    )),
    reference_json TEXT NOT NULL CHECK (
        json_valid(reference_json) AND length(CAST(reference_json AS BLOB)) <= 262144
        AND COALESCE(json_extract(reference_json, '$.kind') = kind, 0)
    ),
    PRIMARY KEY (case_id, ref_id)
);

CREATE TABLE provenance_assertion_versions (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    version_id TEXT NOT NULL,
    logical_key TEXT NOT NULL CHECK (length(trim(logical_key)) BETWEEN 1 AND 4096),
    subject_ref_id TEXT NOT NULL,
    relation_kind TEXT NOT NULL CHECK (relation_kind IN (
        'content_dependency', 'required_input', 'selected_replica', 'native_recovery',
        'observation', 'deployment_control', 'corroboration', 'conflict'
    )),
    content_sha256 TEXT NOT NULL CHECK (
        length(content_sha256) = 64 AND content_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    version_json TEXT NOT NULL CHECK (
        json_valid(version_json) AND length(CAST(version_json AS BLOB)) <= 262144
        AND COALESCE(json_extract(version_json, '$.identity.caseId') = case_id, 0)
        AND COALESCE(json_extract(version_json, '$.identity.logicalKey') = logical_key, 0)
        AND COALESCE(json_extract(version_json, '$.identity.versionId') = version_id, 0)
        AND COALESCE(json_extract(version_json, '$.contentSha256') = content_sha256, 0)
        AND COALESCE(json_extract(version_json, '$.definition.caseId') = case_id, 0)
        AND COALESCE(json_extract(version_json, '$.definition.logicalKey') = logical_key, 0)
    ),
    ledger_sequence INTEGER NOT NULL CHECK (ledger_sequence > 0),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, version_id),
    UNIQUE (case_id, logical_key, version_id),
    UNIQUE (case_id, ledger_sequence),
    FOREIGN KEY (case_id, subject_ref_id) REFERENCES lineage_evidence_refs(case_id, ref_id)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX idx_provenance_assertion_versions_history
    ON provenance_assertion_versions(case_id, logical_key, ledger_sequence);

CREATE TABLE provenance_assertion_heads (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    logical_key TEXT NOT NULL,
    version_id TEXT NOT NULL,
    ledger_sequence INTEGER NOT NULL CHECK (ledger_sequence > 0),
    PRIMARY KEY (case_id, logical_key),
    FOREIGN KEY (case_id, logical_key, version_id)
        REFERENCES provenance_assertion_versions(case_id, logical_key, version_id)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE provenance_assertion_head_history (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    logical_key TEXT NOT NULL,
    version_id TEXT NOT NULL,
    previous_version_id TEXT,
    ledger_sequence INTEGER NOT NULL CHECK (ledger_sequence > 0),
    PRIMARY KEY (case_id, ledger_sequence),
    FOREIGN KEY (case_id, logical_key, version_id)
        REFERENCES provenance_assertion_versions(case_id, logical_key, version_id)
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (case_id, logical_key, previous_version_id)
        REFERENCES provenance_assertion_versions(case_id, logical_key, version_id)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX idx_provenance_assertion_head_history
    ON provenance_assertion_head_history(case_id, logical_key, ledger_sequence);

CREATE TABLE evidence_support_groups (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    group_id TEXT NOT NULL,
    group_json TEXT NOT NULL CHECK (
        json_valid(group_json) AND length(CAST(group_json AS BLOB)) <= 262144
    ),
    PRIMARY KEY (case_id, group_id)
);

CREATE TABLE evidence_support_links (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    link_id TEXT NOT NULL,
    assertion_version_id TEXT NOT NULL,
    subject_ref_id TEXT NOT NULL,
    input_ref_id TEXT NOT NULL,
    relation_kind TEXT NOT NULL CHECK (relation_kind IN (
        'content_dependency', 'required_input', 'selected_replica', 'native_recovery',
        'observation', 'deployment_control', 'corroboration', 'conflict'
    )),
    group_id TEXT,
    required INTEGER NOT NULL CHECK (required IN (0,1)),
    link_json TEXT NOT NULL CHECK (
        json_valid(link_json) AND length(CAST(link_json AS BLOB)) <= 262144
        AND COALESCE(json_extract(link_json, '$.id') = link_id, 0)
        AND COALESCE(json_extract(link_json, '$.assertion.versionId') = assertion_version_id, 0)
        AND COALESCE(json_extract(link_json, '$.assertion.caseId') = case_id, 0)
        AND COALESCE(json_extract(link_json, '$.relation') = relation_kind, 0)
        AND COALESCE(json_extract(link_json, '$.required') = required, 0)
        AND json_extract(link_json, '$.groupId') IS group_id
    ),
    ledger_sequence INTEGER NOT NULL CHECK (ledger_sequence > 0),
    PRIMARY KEY (case_id, link_id),
    FOREIGN KEY (case_id, assertion_version_id) REFERENCES provenance_assertion_versions(case_id, version_id)
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (case_id, subject_ref_id) REFERENCES lineage_evidence_refs(case_id, ref_id)
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (case_id, input_ref_id) REFERENCES lineage_evidence_refs(case_id, ref_id)
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (case_id, group_id) REFERENCES evidence_support_groups(case_id, group_id)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX idx_evidence_support_links_forward
    ON evidence_support_links(case_id, input_ref_id, ledger_sequence, link_id);
CREATE INDEX idx_evidence_support_links_reverse
    ON evidence_support_links(case_id, subject_ref_id, ledger_sequence, link_id);
CREATE INDEX idx_evidence_support_links_required_assertion
    ON evidence_support_links(
        case_id, assertion_version_id, subject_ref_id, ledger_sequence, link_id, input_ref_id
    ) WHERE required=1;
CREATE INDEX idx_evidence_support_links_required_subject
    ON evidence_support_links(case_id, subject_ref_id, input_ref_id, assertion_version_id)
    WHERE required=1;

CREATE TABLE execution_evidence_links (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    link_id TEXT NOT NULL,
    subject_ref_id TEXT NOT NULL,
    receipt_key TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    work_key TEXT NOT NULL,
    link_json TEXT NOT NULL CHECK (
        json_valid(link_json) AND length(CAST(link_json AS BLOB)) <= 262144
        AND COALESCE(json_extract(link_json, '$.id') = link_id, 0)
        AND COALESCE(json_extract(link_json, '$.runId') = run_id, 0)
        AND COALESCE(json_extract(link_json, '$.workKey') = work_key, 0)
        AND COALESCE(json_extract(link_json, '$.attempt.attemptId') = attempt_id, 0)
        AND COALESCE(json_extract(link_json, '$.attempt.owner') = owner_id, 0)
    ),
    ledger_sequence INTEGER NOT NULL CHECK (ledger_sequence > 0),
    PRIMARY KEY (case_id, link_id),
    FOREIGN KEY (case_id, subject_ref_id) REFERENCES lineage_evidence_refs(case_id, ref_id)
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (case_id, receipt_key) REFERENCES lineage_generation_receipts(case_id, receipt_key)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX idx_execution_evidence_links_subject
    ON execution_evidence_links(case_id, subject_ref_id, ledger_sequence, link_id);

CREATE TABLE lineage_projection_intents (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    intent_id TEXT NOT NULL,
    assertion_version_id TEXT NOT NULL,
    projection TEXT NOT NULL CHECK (length(trim(projection)) BETWEEN 1 AND 512),
    manifest_sha256 TEXT NOT NULL CHECK (
        length(manifest_sha256) = 64 AND manifest_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    ledger_sequence INTEGER NOT NULL CHECK (ledger_sequence > 0),
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','running','failed','completed')),
    owner_id TEXT,
    attempt_number INTEGER NOT NULL DEFAULT 0 CHECK (attempt_number BETWEEN 0 AND 2147483647),
    lease_until_ms INTEGER,
    completed_items INTEGER NOT NULL DEFAULT 0 CHECK (typeof(completed_items) = 'integer' AND completed_items >= 0),
    cursor TEXT CHECK (cursor IS NULL OR length(CAST(cursor AS BLOB)) BETWEEN 1 AND 16384),
    failure_code TEXT CHECK (failure_code IS NULL OR length(trim(failure_code)) BETWEEN 1 AND 512),
    PRIMARY KEY (case_id, intent_id),
    UNIQUE (case_id, assertion_version_id, projection, manifest_sha256),
    FOREIGN KEY (case_id, assertion_version_id) REFERENCES provenance_assertion_versions(case_id, version_id)
        DEFERRABLE INITIALLY DEFERRED,
    CHECK (
        (state = 'pending' AND owner_id IS NULL AND lease_until_ms IS NULL AND failure_code IS NULL)
        OR (state = 'running' AND owner_id IS NOT NULL AND lease_until_ms IS NOT NULL AND failure_code IS NULL)
        OR (state = 'failed' AND owner_id IS NOT NULL AND lease_until_ms IS NULL AND failure_code IS NOT NULL)
        OR (state = 'completed' AND owner_id IS NOT NULL AND lease_until_ms IS NULL AND failure_code IS NULL)
    )
);

CREATE INDEX idx_lineage_projection_recovery
    ON lineage_projection_intents(case_id, state, lease_until_ms, ledger_sequence, intent_id);

CREATE TRIGGER lineage_version_insert_binding BEFORE INSERT ON provenance_assertion_versions
WHEN NOT EXISTS (
    SELECT 1 FROM lineage_evidence_refs AS subject
    WHERE subject.case_id=NEW.case_id AND subject.ref_id=NEW.subject_ref_id
        AND json(subject.reference_json)=json(json_extract(NEW.version_json,'$.definition.subject'))
) OR NOT EXISTS (
    SELECT 1 FROM forensic_ledger WHERE case_id=NEW.case_id AND sequence=NEW.ledger_sequence
        AND action='lineage.assertion.publish' AND resource_id=NEW.version_id
        AND json_extract(details,'$.versionId')=NEW.version_id
        AND json_extract(details,'$.contentSha256')=NEW.content_sha256
        AND json_extract(details,'$.relation')=NEW.relation_kind
)
BEGIN SELECT RAISE(ABORT, 'lineage assertion publication binding is invalid'); END;

CREATE TRIGGER lineage_head_history_insert_binding BEFORE INSERT ON provenance_assertion_head_history
WHEN NOT EXISTS (
    SELECT 1 FROM forensic_ledger WHERE case_id=NEW.case_id AND sequence=NEW.ledger_sequence
        AND action='lineage.assertion.head' AND resource_id=NEW.version_id
        AND json_extract(details,'$.versionId')=NEW.version_id
        AND json_extract(details,'$.previousVersionId') IS NEW.previous_version_id
)
BEGIN SELECT RAISE(ABORT, 'lineage assertion head history binding is invalid'); END;

CREATE TRIGGER lineage_head_insert_binding BEFORE INSERT ON provenance_assertion_heads
WHEN NOT EXISTS (
    SELECT 1 FROM provenance_assertion_head_history WHERE case_id=NEW.case_id
        AND logical_key=NEW.logical_key AND version_id=NEW.version_id
        AND previous_version_id IS NULL AND ledger_sequence=NEW.ledger_sequence
)
BEGIN SELECT RAISE(ABORT, 'lineage assertion initial head binding is invalid'); END;

CREATE TRIGGER lineage_head_no_replace BEFORE INSERT ON provenance_assertion_heads
WHEN EXISTS (SELECT 1 FROM provenance_assertion_heads WHERE case_id=NEW.case_id AND logical_key=NEW.logical_key)
BEGIN SELECT RAISE(ABORT, 'lineage assertion head requires a conditional update'); END;

CREATE TRIGGER lineage_head_update_binding BEFORE UPDATE ON provenance_assertion_heads
WHEN NEW.case_id IS NOT OLD.case_id OR NEW.logical_key IS NOT OLD.logical_key
    OR NEW.ledger_sequence<=OLD.ledger_sequence OR NOT EXISTS (
        SELECT 1 FROM provenance_assertion_head_history WHERE case_id=NEW.case_id
            AND logical_key=NEW.logical_key AND version_id=NEW.version_id
            AND previous_version_id=OLD.version_id AND ledger_sequence=NEW.ledger_sequence
    )
BEGIN SELECT RAISE(ABORT, 'lineage assertion head transition binding is invalid'); END;

CREATE TRIGGER lineage_support_insert_binding BEFORE INSERT ON evidence_support_links
WHEN NOT EXISTS (
    SELECT 1 FROM lineage_evidence_refs AS subject
    JOIN lineage_evidence_refs AS input ON input.case_id=subject.case_id
    JOIN provenance_assertion_versions AS assertion ON assertion.case_id=subject.case_id
        AND assertion.version_id=NEW.assertion_version_id
    WHERE subject.case_id=NEW.case_id AND subject.ref_id=NEW.subject_ref_id
        AND input.ref_id=NEW.input_ref_id AND assertion.subject_ref_id=subject.ref_id
        AND assertion.ledger_sequence=NEW.ledger_sequence
        AND json(subject.reference_json)=json(json_extract(NEW.link_json,'$.subject'))
        AND json(input.reference_json)=json(json_extract(NEW.link_json,'$.input'))
)
BEGIN SELECT RAISE(ABORT, 'lineage support endpoint binding is invalid'); END;

CREATE TRIGGER lineage_execution_insert_binding BEFORE INSERT ON execution_evidence_links
WHEN NOT EXISTS (
    SELECT 1 FROM lineage_evidence_refs AS subject
    JOIN lineage_generation_receipts AS receipt ON receipt.case_id=subject.case_id
    JOIN structure_runs AS run ON run.case_id=subject.case_id AND run.run_id=NEW.run_id
    JOIN structure_run_activity_links AS activity_link ON activity_link.case_id=run.case_id
        AND activity_link.run_id=run.run_id AND activity_link.attempt_id=NEW.attempt_id
        AND activity_link.work_key=NEW.work_key
    JOIN structure_activities AS activity ON activity.case_id=activity_link.case_id
        AND activity.run_id=activity_link.activity_run_id AND activity.work_key=activity_link.work_key
    WHERE subject.case_id=NEW.case_id AND subject.ref_id=NEW.subject_ref_id
        AND receipt.receipt_key=NEW.receipt_key AND run.current_attempt_id=NEW.attempt_id
        AND run.owner_id=NEW.owner_id
        AND activity.owner_id=NEW.owner_id AND activity.attempt_id=NEW.attempt_id
        AND activity.state='succeeded' AND activity.output_receipt=receipt.receipt_id
        AND EXISTS(SELECT 1 FROM structure_receipt_runs AS usage
            WHERE usage.case_id=NEW.case_id AND usage.run_id=NEW.run_id
                AND usage.attempt_id=NEW.attempt_id AND usage.owner_id=NEW.owner_id
                AND usage.receipt_id=receipt.receipt_id)
        AND json(subject.reference_json)=json(json_extract(NEW.link_json,'$.subject'))
        AND json(receipt.reference_json)=json(json_extract(NEW.link_json,'$.verification.receipt'))
) OR NOT EXISTS (
    SELECT 1 FROM forensic_ledger WHERE case_id=NEW.case_id AND sequence=NEW.ledger_sequence
        AND action='lineage.execution.record' AND resource_id=NEW.link_id
)
BEGIN SELECT RAISE(ABORT, 'lineage execution publication binding is invalid'); END;

CREATE TRIGGER lineage_receipt_insert_binding BEFORE INSERT ON lineage_generation_receipts
WHEN NOT EXISTS (
    SELECT 1 FROM data_sources AS source JOIN source_revisions AS revision ON revision.source_id=source.id
    WHERE source.id=NEW.source_id AND source.case_id=NEW.case_id AND revision.revision=NEW.source_revision
        AND revision.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=source.id)
) OR (
    NEW.receipt_kind IN ('read_verification','snapshot_analysis') AND NOT EXISTS (
        SELECT 1 FROM structure_receipt_bodies AS receipt
        WHERE receipt.case_id=NEW.case_id AND receipt.receipt_id=NEW.receipt_id
            AND receipt.source_id=NEW.source_id AND receipt.source_revision=NEW.source_revision
            AND json_extract(receipt.receipt_json,'$.receipt.generationIdentity')=NEW.generation
            AND ((NEW.receipt_kind='read_verification' AND receipt.receipt_kind='range')
                OR (NEW.receipt_kind='snapshot_analysis' AND receipt.receipt_kind='snapshot'))
    )
) OR (
    NEW.receipt_kind='observation_publication' AND NOT EXISTS (
        SELECT 1 FROM published_observation_receipts WHERE case_id=NEW.case_id AND source_id=NEW.source_id
            AND source_revision=NEW.source_revision AND generation=NEW.generation
            AND receipt=NEW.receipt_id
    )
) OR (
    NEW.receipt_kind='source_publication' AND NOT EXISTS (
        SELECT 1 FROM structure_view_attempts AS attempt
        JOIN data_source_catalog_publications AS publication ON publication.data_source_id=attempt.derived_source_id
            AND publication.attempt_id=attempt.attempt_id AND publication.input_fingerprint=attempt.input_fingerprint
        WHERE attempt.case_id=NEW.case_id AND attempt.derived_source_id=NEW.source_id AND attempt.generation=NEW.generation
            AND attempt.receipt=NEW.receipt_id AND publication.catalog_digest=NEW.receipt_id AND publication.state='published'
    )
)
BEGIN SELECT RAISE(ABORT, 'lineage receipt publication binding is invalid'); END;

CREATE TRIGGER lineage_reference_insert_binding BEFORE INSERT ON lineage_evidence_refs
WHEN (NEW.kind IN ('source_revision','observation') AND NOT EXISTS (
    SELECT 1 FROM data_sources AS source JOIN source_revisions AS revision ON revision.source_id=source.id
    WHERE source.case_id=NEW.case_id AND source.id=json_extract(NEW.reference_json,'$.sourceRevision.sourceId')
        AND json_extract(NEW.reference_json,'$.sourceRevision.caseId')=NEW.case_id
        AND revision.revision=json_extract(NEW.reference_json,'$.sourceRevision.revision')
        AND revision.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=source.id)
)) OR (NEW.kind IN ('file','artifact','timeline','finding','report','target') AND NOT EXISTS (
    SELECT 1 FROM lineage_generation_receipts AS receipt
    JOIN data_sources AS source ON source.id=receipt.source_id AND source.case_id=receipt.case_id
    WHERE receipt.case_id=NEW.case_id AND json_extract(NEW.reference_json,'$.generation.sourceRevision.caseId')=NEW.case_id
        AND receipt.source_id=json_extract(NEW.reference_json,'$.generation.sourceRevision.sourceId')
        AND receipt.source_revision=json_extract(NEW.reference_json,'$.generation.sourceRevision.revision')
        AND receipt.generation=json_extract(NEW.reference_json,'$.generation.generation')
        AND receipt.source_revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=source.id)
)) OR (NEW.kind='receipt' AND NOT EXISTS (
    SELECT 1 FROM lineage_generation_receipts WHERE case_id=NEW.case_id AND receipt_key=NEW.ref_id
        AND json(reference_json)=json(json_extract(NEW.reference_json,'$.receipt'))
)) OR (NEW.kind='assertion' AND NOT EXISTS (
    SELECT 1 FROM provenance_assertion_versions WHERE case_id=NEW.case_id
        AND json_extract(NEW.reference_json,'$.identity.caseId')=NEW.case_id
        AND version_id=json_extract(NEW.reference_json,'$.identity.versionId')
        AND logical_key=json_extract(NEW.reference_json,'$.identity.logicalKey')
)) OR (NEW.kind='object_version' AND NOT EXISTS (
    SELECT 1 FROM storage_object_versions AS version
    JOIN storage_objects AS object ON object.id=version.storage_object_id
    WHERE object.case_id=NEW.case_id AND json_extract(NEW.reference_json,'$.caseId')=NEW.case_id
        AND version.id=json_extract(NEW.reference_json,'$.objectVersionId')
)) OR (NEW.kind='observation' AND NOT EXISTS (
    SELECT 1 FROM structure_observations WHERE case_id=NEW.case_id
        AND id=json_extract(NEW.reference_json,'$.observationId')
        AND source_id=json_extract(NEW.reference_json,'$.sourceRevision.sourceId')
        AND source_revision=json_extract(NEW.reference_json,'$.sourceRevision.revision') AND state='published'
))
BEGIN SELECT RAISE(ABORT, 'lineage evidence reference binding is invalid'); END;

CREATE TRIGGER lineage_generation_receipts_no_update BEFORE UPDATE ON lineage_generation_receipts
BEGIN SELECT RAISE(ABORT, 'lineage generation receipts are immutable'); END;
CREATE TRIGGER lineage_generation_receipts_no_replace BEFORE INSERT ON lineage_generation_receipts
WHEN EXISTS (SELECT 1 FROM lineage_generation_receipts WHERE case_id=NEW.case_id AND
    (receipt_key=NEW.receipt_key OR (receipt_kind=NEW.receipt_kind AND receipt_id=NEW.receipt_id)))
BEGIN SELECT RAISE(ABORT, 'lineage generation receipt already exists'); END;
CREATE TRIGGER lineage_generation_receipts_no_delete BEFORE DELETE ON lineage_generation_receipts
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'lineage generation receipts cannot be deleted'); END;

CREATE TRIGGER lineage_evidence_refs_no_update BEFORE UPDATE ON lineage_evidence_refs
BEGIN SELECT RAISE(ABORT, 'lineage evidence references are immutable'); END;
CREATE TRIGGER lineage_evidence_refs_no_replace BEFORE INSERT ON lineage_evidence_refs
WHEN EXISTS (SELECT 1 FROM lineage_evidence_refs WHERE case_id=NEW.case_id AND ref_id=NEW.ref_id)
BEGIN SELECT RAISE(ABORT, 'lineage evidence reference already exists'); END;
CREATE TRIGGER lineage_evidence_refs_no_delete BEFORE DELETE ON lineage_evidence_refs
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'lineage evidence references cannot be deleted'); END;

CREATE TRIGGER provenance_assertion_versions_no_update BEFORE UPDATE ON provenance_assertion_versions
BEGIN SELECT RAISE(ABORT, 'assertion versions are immutable'); END;
CREATE TRIGGER provenance_assertion_versions_no_replace BEFORE INSERT ON provenance_assertion_versions
WHEN EXISTS (SELECT 1 FROM provenance_assertion_versions WHERE case_id=NEW.case_id
    AND (version_id=NEW.version_id OR ledger_sequence=NEW.ledger_sequence))
BEGIN SELECT RAISE(ABORT, 'assertion version already exists'); END;
CREATE TRIGGER provenance_assertion_versions_no_delete BEFORE DELETE ON provenance_assertion_versions
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'assertion versions cannot be deleted'); END;

CREATE TRIGGER provenance_assertion_head_history_no_update BEFORE UPDATE ON provenance_assertion_head_history
BEGIN SELECT RAISE(ABORT, 'assertion head history is immutable'); END;
CREATE TRIGGER provenance_assertion_head_history_no_replace BEFORE INSERT ON provenance_assertion_head_history
WHEN EXISTS (SELECT 1 FROM provenance_assertion_head_history WHERE case_id=NEW.case_id AND ledger_sequence=NEW.ledger_sequence)
BEGIN SELECT RAISE(ABORT, 'assertion head history already exists'); END;
CREATE TRIGGER provenance_assertion_head_history_no_delete BEFORE DELETE ON provenance_assertion_head_history
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'assertion head history cannot be deleted'); END;

CREATE TRIGGER evidence_support_groups_no_update BEFORE UPDATE ON evidence_support_groups
BEGIN SELECT RAISE(ABORT, 'evidence support groups are immutable'); END;
CREATE TRIGGER evidence_support_groups_no_replace BEFORE INSERT ON evidence_support_groups
WHEN EXISTS (SELECT 1 FROM evidence_support_groups WHERE case_id=NEW.case_id AND group_id=NEW.group_id)
BEGIN SELECT RAISE(ABORT, 'evidence support group already exists'); END;
CREATE TRIGGER evidence_support_groups_no_delete BEFORE DELETE ON evidence_support_groups
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'evidence support groups cannot be deleted'); END;

CREATE TRIGGER evidence_support_links_no_update BEFORE UPDATE ON evidence_support_links
BEGIN SELECT RAISE(ABORT, 'evidence support links are immutable'); END;
CREATE TRIGGER evidence_support_links_no_replace BEFORE INSERT ON evidence_support_links
WHEN EXISTS (SELECT 1 FROM evidence_support_links WHERE case_id=NEW.case_id AND link_id=NEW.link_id)
BEGIN SELECT RAISE(ABORT, 'evidence support link already exists'); END;
CREATE TRIGGER evidence_support_links_no_delete BEFORE DELETE ON evidence_support_links
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'evidence support links cannot be deleted'); END;

CREATE TRIGGER execution_evidence_links_no_update BEFORE UPDATE ON execution_evidence_links
BEGIN SELECT RAISE(ABORT, 'execution evidence links are immutable'); END;
CREATE TRIGGER execution_evidence_links_no_replace BEFORE INSERT ON execution_evidence_links
WHEN EXISTS (SELECT 1 FROM execution_evidence_links WHERE case_id=NEW.case_id AND link_id=NEW.link_id)
BEGIN SELECT RAISE(ABORT, 'execution evidence link already exists'); END;
CREATE TRIGGER execution_evidence_links_no_delete BEFORE DELETE ON execution_evidence_links
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'execution evidence links cannot be deleted'); END;

CREATE TRIGGER lineage_projection_identity_immutable BEFORE UPDATE ON lineage_projection_intents
WHEN NEW.case_id IS NOT OLD.case_id OR NEW.intent_id IS NOT OLD.intent_id
    OR NEW.assertion_version_id IS NOT OLD.assertion_version_id OR NEW.projection IS NOT OLD.projection
    OR NEW.manifest_sha256 IS NOT OLD.manifest_sha256 OR NEW.ledger_sequence IS NOT OLD.ledger_sequence
BEGIN SELECT RAISE(ABORT, 'lineage projection intent identity is immutable'); END;
CREATE TRIGGER lineage_projection_no_replace BEFORE INSERT ON lineage_projection_intents
WHEN EXISTS (SELECT 1 FROM lineage_projection_intents WHERE case_id=NEW.case_id AND
    (intent_id=NEW.intent_id OR (assertion_version_id=NEW.assertion_version_id
        AND projection=NEW.projection AND manifest_sha256=NEW.manifest_sha256)))
BEGIN SELECT RAISE(ABORT, 'lineage projection intent already exists'); END;
CREATE TRIGGER lineage_projection_transition BEFORE UPDATE ON lineage_projection_intents
WHEN NEW.completed_items < OLD.completed_items OR NOT (
    (OLD.state IN ('pending','failed') AND NEW.state='running'
        AND NEW.attempt_number=OLD.attempt_number+1)
    OR (OLD.state='running' AND NEW.state IN ('running','completed','failed')
        AND NEW.owner_id=OLD.owner_id AND NEW.attempt_number=OLD.attempt_number)
    OR (OLD.state='running' AND NEW.state='pending'
        AND NEW.attempt_number=OLD.attempt_number)
)
BEGIN SELECT RAISE(ABORT, 'lineage projection transition is invalid'); END;
CREATE TRIGGER lineage_projection_no_delete BEFORE DELETE ON lineage_projection_intents
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN SELECT RAISE(ABORT, 'lineage projection intents cannot be deleted'); END;
