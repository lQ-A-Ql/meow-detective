use super::*;

#[test]
fn extension_preserves_case_and_rejects_names_without_an_extension() {
    assert_eq!(extension("Report.PDF").as_deref(), Some("PDF"));
    for name in ["hostname", ".gitignore", "name."] {
        assert_eq!(extension(name), None);
    }
}

#[test]
fn system_visibility_is_inherited_from_any_parent_directory() {
    assert_eq!(
        visibility("entry", "$Recycle.Bin/SID/entry", false, false),
        (true, true)
    );
    assert_eq!(
        visibility(".profile", "home/user/.profile", false, false),
        (true, false)
    );
}
