CREATE TABLE storage_lvm_members (
    version_id TEXT NOT NULL REFERENCES storage_object_versions(id) ON DELETE CASCADE,
    parent_id TEXT NOT NULL,
    pv_id TEXT NOT NULL,
    pv_uuid TEXT NOT NULL,
    vg_id TEXT NOT NULL,
    vg_name TEXT NOT NULL,
    PRIMARY KEY(version_id,parent_id,pv_id)
);
CREATE TRIGGER storage_lvm_members_immutable BEFORE UPDATE ON storage_lvm_members
BEGIN SELECT RAISE(ABORT,'LVM member mapping is immutable'); END;
