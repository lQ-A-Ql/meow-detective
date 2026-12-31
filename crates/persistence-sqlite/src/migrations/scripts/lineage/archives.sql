CREATE TABLE lineage_archives (
    case_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('namespace','native-processing')),
    source_revision INTEGER NOT NULL CHECK(source_revision >= 0),
    manifest_sha256 TEXT NOT NULL CHECK(length(manifest_sha256)=64),
    archive_sha256 TEXT NOT NULL CHECK(length(archive_sha256)=64),
    fact_count INTEGER NOT NULL CHECK(fact_count>0),
    ledger_sequence INTEGER NOT NULL CHECK(ledger_sequence>0),
    PRIMARY KEY(case_id,intent_id),
    UNIQUE(case_id,ledger_sequence),
    FOREIGN KEY(case_id,intent_id) REFERENCES lineage_projection_intents(case_id,intent_id)
);
CREATE INDEX lineage_archives_by_source
    ON lineage_archives(case_id,source_id,source_revision,ledger_sequence);
CREATE TRIGGER lineage_archive_binding BEFORE INSERT ON lineage_archives
WHEN NOT EXISTS (
    SELECT 1 FROM lineage_projection_intents AS intent
    JOIN forensic_ledger AS ledger ON ledger.case_id=intent.case_id
      AND ledger.sequence=NEW.ledger_sequence
    WHERE intent.case_id=NEW.case_id AND intent.intent_id=NEW.intent_id
      AND intent.state='running' AND intent.projection='native-execution-facts-v1'
      AND intent.manifest_sha256=NEW.manifest_sha256
      AND ledger.action='lineage.archive.publish' AND ledger.resource_id=NEW.intent_id
      AND json_extract(ledger.details,'$.root')=NEW.archive_sha256
      AND json_extract(ledger.details,'$.count')=NEW.fact_count
      AND json_extract(ledger.details,'$.sourceId')=NEW.source_id
      AND json_extract(ledger.details,'$.kind')=NEW.kind
      AND json_extract(ledger.details,'$.revision')=NEW.source_revision
      AND json_extract(ledger.details,'$.manifest')=NEW.manifest_sha256
)
BEGIN SELECT RAISE(ABORT, 'invalid lineage archive binding'); END;
CREATE TRIGGER lineage_archive_no_replace BEFORE INSERT ON lineage_archives
WHEN EXISTS (SELECT 1 FROM lineage_archives WHERE case_id=NEW.case_id
    AND (intent_id=NEW.intent_id OR ledger_sequence=NEW.ledger_sequence))
BEGIN SELECT RAISE(ABORT, 'duplicate lineage archive'); END;
CREATE TRIGGER lineage_archive_immutable BEFORE UPDATE ON lineage_archives
BEGIN SELECT RAISE(ABORT, 'immutable lineage archive'); END;
CREATE TRIGGER lineage_archive_retained BEFORE DELETE ON lineage_archives
BEGIN SELECT RAISE(ABORT, 'immutable lineage archive'); END;

CREATE TABLE lineage_investigation_archives (
    case_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    canonical_intent TEXT NOT NULL,
    environment_id TEXT NOT NULL REFERENCES environment_objects(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES data_sources(id) ON DELETE CASCADE,
    PRIMARY KEY(case_id,intent_id),
    UNIQUE(case_id,canonical_intent),
    FOREIGN KEY(case_id,intent_id) REFERENCES lineage_projection_intents(case_id,intent_id),
    FOREIGN KEY(case_id,canonical_intent) REFERENCES lineage_archives(case_id,intent_id)
);
CREATE TRIGGER lineage_investigation_archive_binding BEFORE INSERT ON lineage_investigation_archives
WHEN NOT EXISTS (
    SELECT 1 FROM lineage_projection_intents AS i
    JOIN lineage_projection_intents AS c ON c.case_id=i.case_id
      AND c.assertion_version_id=i.assertion_version_id AND c.manifest_sha256=i.manifest_sha256
    JOIN lineage_archives AS a ON a.case_id=c.case_id AND a.intent_id=c.intent_id
    WHERE i.case_id=NEW.case_id AND i.intent_id=NEW.intent_id AND i.state='running'
      AND c.intent_id=NEW.canonical_intent AND c.state='completed'
      AND i.projection='native-investigation-v1' AND a.kind='native-processing'
      AND a.source_id=NEW.source_id AND NEW.environment_id='source:'||a.source_id||'@'||a.source_revision
      AND a.source_revision=(SELECT max(revision) FROM source_revisions WHERE source_id=a.source_id)
)
BEGIN SELECT RAISE(ABORT, 'invalid investigation archive binding'); END;
