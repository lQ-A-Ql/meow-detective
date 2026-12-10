use super::runtime_api as structure_runtime;
use structure_runtime::structure_runtime::{
    native_catalog::{register_native_catalog, NativeCatalogInput},
    ExecutableRegistry,
};

use super::catalog_fixture::Fixture;

impl Fixture {
    pub fn registry(&self, inputs: Vec<NativeCatalogInput>) -> ExecutableRegistry {
        let mut registry = ExecutableRegistry::new(9).unwrap();
        register_native_catalog(&mut registry, inputs, None, None).unwrap();
        registry
    }
}
