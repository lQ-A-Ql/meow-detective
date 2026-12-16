use super::runtime_api as structure_runtime;
use domain::structure::TargetSelector;
use structure_runtime::structure_runtime::catalog_namespace_target;
use structure_runtime::structure_runtime::native_catalog_activity;
use structure_runtime::structure_runtime::native_source_seed;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::CapabilityEntry;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeCatalogInput;

use super::catalog_fixture::Fixture;

impl Fixture {
    pub fn namespace_targets(
        &self,
        input: &NativeCatalogInput,
    ) -> (CapabilityEntry, TargetSelector, TargetSelector) {
        let request = self.request(vec![input.capture.clone()]);
        let seed = native_source_seed(
            &self.connection,
            &input.capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap();
        let activity =
            native_catalog_activity(&request, &input.capture, &seed, input.max_import_workers)
                .unwrap();
        let registry = self.registry(vec![input.clone()]);
        let owner = self.running(&request, "namespace-binding");
        self.admit(&owner, &activity);
        let output = self
            .execute(&registry, &request, &owner, &activity)
            .unwrap();
        let NativeActivityResult::Catalog(result) = output.native.as_ref().unwrap() else {
            panic!()
        };
        let namespace = catalog_namespace_target(result).unwrap().unwrap();
        let locator = result.namespace.as_ref().unwrap();
        let mut snapshot = locator.open(self.root.path()).unwrap();
        let file = snapshot
            .page(None)
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.is_file())
            .unwrap();
        let file = TargetSelector::File {
            view_id: namespace.view_id().into(),
            namespace_snapshot: locator.snapshot_id.clone(),
            file_entry_id: file.id,
            stream: None,
            range: None,
        };
        (
            output.capabilities.into_iter().next().unwrap(),
            namespace,
            file,
        )
    }
}
