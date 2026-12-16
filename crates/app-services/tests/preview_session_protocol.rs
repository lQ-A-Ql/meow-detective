#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::EvidenceService;
use prost::Message;
use transport::proto::meow::preview::content::v1 as wire;

#[test]
fn text_document_and_media_commands_reuse_the_opened_source_binding() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("note.txt"), b"first line\nsecond line\n").unwrap();
    let preview = std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default());
    let service = EvidenceService::new(
        preview.clone(),
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_write(|connection| {
            let source = case.building_source(
                connection,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "note", "note.txt", 23);
            let handle = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &case.file_reference(connection, "ds:source:note"),
                    None,
                )
                .unwrap();
            let preview = service
                .text_preview(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &handle.info.handle_id,
                    Some(1024),
                )
                .unwrap();
            assert_eq!(preview.value.content, "first line\nsecond line\n");
            assert_eq!(preview.binding, handle.binding);
            let bytes = transport::preview::content::text_response(Ok(preview));
            let response = wire::TextPreviewResponse::decode(bytes.as_slice()).unwrap();
            let Some(wire::text_preview_response::Result::Value(text)) = response.result else {
                panic!("text preview requires a value");
            };
            assert_eq!(text.line_count, 2);
            assert_eq!(
                transport::binding::from_proto(text.binding.as_ref().unwrap()).unwrap(),
                handle.binding
            );
            assert!(text.hex_dump.is_none());
            assert!(service
                .close(&case.active.meta.id, &handle.info.handle_id)
                .unwrap());
            assert!(service
                .text_preview(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &handle.info.handle_id,
                    None,
                )
                .is_err());
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}
