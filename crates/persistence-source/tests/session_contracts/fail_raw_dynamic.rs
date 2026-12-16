// error-code: E0061
pub fn read(
    session: &dyn persistence_source::SourceReadAccess<Mode = persistence_source::ReadOnly>,
) {
    let _ = session.raw_conn();
}
