//! Explicit workstation entry point. The standard matrix's switches stay frozen.
use source_kernel::resources::{process_resource_policy, ResourceProfile};

pub(super) fn run() {
    let _pressure = super::resource_observations::start(ResourceProfile::Workstation);
    let path = std::env::var_os("FORENSICS_IMPORT_FIXTURE")
        .map(std::path::PathBuf::from)
        .expect("set FORENSICS_IMPORT_FIXTURE");
    let workers = std::env::var("FORENSICS_IMPORT_BENCH_WORKERS")
        .expect("set explicit workstation worker count")
        .parse::<usize>()
        .expect("valid worker count");
    assert!([1, 2, 4, 8, 16].contains(&workers));
    let payload = super::streaming::capture_import_profile(&path, workers);
    assert_eq!(
        process_resource_policy().profile,
        ResourceProfile::Workstation
    );
    assert!(payload["mftReadersMaxPartitionOpened"]
        .as_u64()
        .is_some_and(|count| count > 0));
    eprintln!("[import-benchmark] {payload}");
}
