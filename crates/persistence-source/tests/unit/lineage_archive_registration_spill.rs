use super::*;

#[test]
fn registration_replay_rejects_a_truncated_or_extended_spill() {
    let file = tempfile::tempfile().unwrap();
    let mut spill = VerifiedRegistration {
        file: Rc::new(RefCell::new(file)),
        count: 1,
        execution: None,
        bytes: 4,
        digest: *blake3::hash(&[]).as_bytes(),
    };
    assert!(matches!(
        spill.visit_batches(&mut |_| panic!("no complete input")),
        Err(Error::Database(DbError::Io(error)))
            if error.kind() == std::io::ErrorKind::UnexpectedEof
    ));
    spill.count = 0;
    spill.file.borrow_mut().write_all(&[1]).unwrap();
    assert!(matches!(
        spill.visit_batches(&mut |_| panic!("empty input")),
        Err(Error::Conflict("archive registration spill"))
    ));
}
