use super::*;
use domain::{evidence_lineage::EvidenceRef, file_catalog::FileJumpRequest};
use domain::{EntryType, FileEntryId};

#[test]
fn jump_preserves_missing_parent_cycles_and_depth_limits() {
    let fixture = NativeSourceFixture::new("ds", "case-jump");
    let connection = &fixture.connection;
    let mut directory = sort_entry("directory", EntryType::Directory, false, false, false, None);
    directory.parent_id = Some(FileEntryId("absent".into()));
    let repo = FileRepo::new(connection);
    repo.insert_batch(std::slice::from_ref(&directory)).unwrap();
    fixture.seal();
    let generation = fixture.catalog_generation();
    let request = FileJumpRequest {
        file_ref: EvidenceRef::file(generation.clone(), directory.id.clone()).unwrap(),
        show_hidden: false,
        page_limit: 20,
        sort_key: Default::default(),
        sort_direction: Default::default(),
    };
    let context = get_file_jump_context(connection, &request, &generation).unwrap();
    assert!(!context.ancestors_complete);
    assert_eq!(context.row_offset, 0);

    directory.parent_id = Some(directory.id.clone());
    repo.insert_batch(std::slice::from_ref(&directory)).unwrap();
    fixture.seal();
    let generation = fixture.catalog_generation();
    let request = FileJumpRequest {
        file_ref: EvidenceRef::file(generation.clone(), directory.id.clone()).unwrap(),
        ..request
    };
    assert!(
        !get_file_jump_context(connection, &request, &generation)
            .unwrap()
            .ancestors_complete
    );

    let mut child = sort_entry("child", EntryType::File, false, false, false, None);
    child.parent_id = Some(FileEntryId("missing-directory".into()));
    repo.insert_batch(std::slice::from_ref(&child)).unwrap();
    fixture.seal();
    let generation = fixture.catalog_generation();
    assert!(matches!(
        get_file_jump_context(
            connection,
            &FileJumpRequest {
                file_ref: EvidenceRef::file(generation.clone(), child.id).unwrap(),
                ..request.clone()
            },
            &generation,
        ),
        Err(FileServiceError::NotFound(_)),
    ));
    let (_, complete) = repo.find_ancestor_chain(&directory.id, 0).unwrap();
    assert!(!complete);
}
