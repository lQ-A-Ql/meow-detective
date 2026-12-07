ALTER TABLE source_capability ADD COLUMN result_generation_name TEXT;
ALTER TABLE source_capability ADD COLUMN result_record_revision INTEGER CHECK (result_record_revision >= 0);
