use super::LvmPublications;

#[test]
fn duplicate_lvm_publication_defers_without_blocking_other_volumes() {
    let publications = LvmPublications::default();
    let first = publications.try_admit_source("first".into()).unwrap();
    let other = publications.try_admit_source("other".into()).unwrap();
    let duplicate = publications.try_admit_source("first".into()).err().unwrap();
    assert!(crate::structure_runtime::proof_state::is_admission_busy(
        &duplicate
    ));
    drop(first);
    assert!(publications.try_admit_source("first".into()).is_ok());
    assert!(publications.try_admit_source("other".into()).is_err());
    drop(other);
    assert!(publications.try_admit_source("other".into()).is_ok());
}
