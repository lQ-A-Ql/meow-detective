use domain::structure::{RunOwner, StructureRequest};

use super::catalog_fixture::Fixture;

impl Fixture {
    pub fn running_without_job(&self, request: &StructureRequest, name: &str) -> RunOwner {
        self.create_running(request, name, None)
    }
}
