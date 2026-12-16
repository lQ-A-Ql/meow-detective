// error-code: E0277
pub struct Foreign;
impl persistence_source::SourceReadAccess for Foreign {
    type Mode = persistence_source::ReadOnly;
}
