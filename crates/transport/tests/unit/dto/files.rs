use super::*;
use crate::proto::meow::evidence::v1::{
    FileEntryRow, FileExtractionResult, FileJumpContext, FileTreeNode,
};
use crate::proto_json::{from_value, to_value};

#[test]
fn file_extraction_progress_serializes_as_camel_case() {
    let dto = FileExtractionProgressDto {
        operation_id: "operation-1".into(),
        file_id: "ds:source-1:file-1".into(),
        phase: FileExtractionPhaseDto::Copying,
        bytes_written: 1024,
        total_bytes: Some(4096),
        percent: Some(25),
    };
    let value = serde_json::to_value(dto).unwrap();
    assert_eq!(value["operationId"], "operation-1");
    assert_eq!(value["fileId"], "ds:source-1:file-1");
    assert_eq!(value["phase"], "copying");
    assert_eq!(value["bytesWritten"], 1024);
    assert_eq!(value["totalBytes"], 4096);
    assert_eq!(value["percent"], 25);
}

#[test]
fn file_extraction_result_preserves_integrity_fields_in_proto_json() {
    let result = FileExtractionResult {
        file_id: "ds:source-1:file-1".into(),
        bytes_written: 12,
        source_size: Some(12),
        sha256: "a".repeat(64),
        destination_file_name: "evidence.bin".into(),
        size_verified: true,
        audit_persisted: false,
        warning: Some("audit unavailable".into()),
    };
    let value = to_value("meow.evidence.v1.FileExtractionResult", &result).unwrap();
    assert_eq!(value["fileId"], "ds:source-1:file-1");
    assert_eq!(value["bytesWritten"], "12");
    assert_eq!(value["sourceSize"], "12");
    assert_eq!(value["destinationFileName"], "evidence.bin");
    assert_eq!(value["sizeVerified"], true);
    assert!(value.get("auditPersisted").is_none());
    assert_eq!(
        from_value::<FileExtractionResult>("meow.evidence.v1.FileExtractionResult", value).unwrap(),
        result
    );
}

#[test]
fn file_extraction_finalizing_phase_serializes_as_camel_case() {
    assert_eq!(
        serde_json::to_value(FileExtractionPhaseDto::Finalizing).unwrap(),
        "finalizing"
    );
    assert_eq!(
        serde_json::to_value(FileExtractionPhaseDto::CompletedWithWarning).unwrap(),
        "completedWithWarning"
    );
}

#[test]
fn file_entry_row_preserves_visibility_attributes_and_unix_mode() {
    let row = FileEntryRow {
        id: "file-1".into(),
        parent_id: Some("root".into()),
        path: "/etc/shadow".into(),
        name: "shadow".into(),
        entry_type: "file".into(),
        size: Some(42),
        deleted: true,
        hidden: true,
        read_only: true,
        archive: true,
        unix_mode: Some(0o100640),
        ..FileEntryRow::default()
    };
    let value = to_value("meow.evidence.v1.FileEntryRow", &row).unwrap();
    assert_eq!(value["readOnly"], true);
    assert_eq!(value["archive"], true);
    assert_eq!(value["unixMode"], 0o100640);
    assert_eq!(value["parentId"], "root");
    assert_eq!(value["entryType"], "file");
    assert_eq!(value["deleted"], true);
    assert_eq!(value["hidden"], true);
    assert!(value.get("read_only").is_none());
    assert_eq!(
        from_value::<FileEntryRow>("meow.evidence.v1.FileEntryRow", value).unwrap(),
        row
    );
}

#[test]
fn file_tree_node_preserves_optional_presence_and_source_identity() {
    let node = FileTreeNode {
        id: "node-1".into(),
        name: "System Volume Information".into(),
        depth: 1,
        data_source_id: Some("source-1".into()),
        entry_type: Some("directory".into()),
        hidden: true,
        system: true,
        active: Some(false),
        ..FileTreeNode::default()
    };
    let value = to_value("meow.evidence.v1.FileTreeNode", &node).unwrap();
    assert_eq!(value["dataSourceId"], "source-1");
    assert_eq!(value["entryType"], "directory");
    assert_eq!(value["active"], false);
    assert_eq!(value["system"], true);
    assert!(value.get("hasChildren").is_none());
    assert_eq!(
        from_value::<FileTreeNode>("meow.evidence.v1.FileTreeNode", value).unwrap(),
        node
    );
}

#[test]
fn file_jump_context_preserves_ordered_ancestors_and_exact_row_offset() {
    let context = FileJumpContext {
        target: Some(FileEntryRow {
            id: "file-1".into(),
            ..FileEntryRow::default()
        }),
        directory: Some(FileEntryRow {
            id: "dir-1".into(),
            ..FileEntryRow::default()
        }),
        ancestor_directory_ids: vec!["root".into(), "dir-1".into()],
        ancestors_complete: true,
        row_offset: 500,
        ..FileJumpContext::default()
    };
    let value = to_value("meow.evidence.v1.FileJumpContext", &context).unwrap();
    assert_eq!(value["rowOffset"], "500");
    assert_eq!(value["ancestorDirectoryIds"][0], "root");
    assert_eq!(
        from_value::<FileJumpContext>("meow.evidence.v1.FileJumpContext", value).unwrap(),
        context
    );
}
