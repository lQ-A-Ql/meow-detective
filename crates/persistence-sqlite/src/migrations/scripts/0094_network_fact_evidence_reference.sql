DELETE FROM infrastructure_network_facts;
ALTER TABLE infrastructure_network_facts ADD COLUMN evidence_ref_json TEXT NOT NULL;
