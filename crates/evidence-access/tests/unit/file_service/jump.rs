use super::*;
use domain::{EntryType, FileEntryId};
use transport::commands::GetFileJumpContextRequest;

#[test]
fn jump_preserves_missing_parent_cycles_and_depth_limits() {
    let (_root, connection) = standalone_file_entries_connection("ds");
    let mut directory = sort_entry("directory", EntryType::Directory, false, false, false, None);
    directory.parent_id = Some(FileEntryId("absent".into()));
    let repo = FileRepo::new(&connection);
    repo.insert_batch(&[directory.clone()]).unwrap();
    let request = GetFileJumpContextRequest {
        file_id: directory.id.0.clone(),
        show_hidden: false,
        page_limit: 20,
        sort_key: Default::default(),
        sort_direction: Default::default(),
    };
    let context = get_file_jump_context(&connection, &request).unwrap();
    assert!(!context.ancestors_complete);
    assert_eq!(context.row_offset, 0);

    directory.parent_id = Some(directory.id.clone());
    repo.insert_batch(&[directory.clone()]).unwrap();
    assert!(
        !get_file_jump_context(&connection, &request)
            .unwrap()
            .ancestors_complete
    );

    let mut child = sort_entry("child", EntryType::File, false, false, false, None);
    child.parent_id = Some(FileEntryId("missing-directory".into()));
    repo.insert_batch(&[child.clone()]).unwrap();
    assert!(matches!(
        get_file_jump_context(
            &connection,
            &GetFileJumpContextRequest {
                file_id: child.id.0,
                ..request.clone()
            }
        ),
        Err(FileServiceError::NotFound(_)),
    ));
    let (_, complete) = repo.find_ancestor_chain(&directory.id, 0).unwrap();
    assert!(!complete);
}
