use super::catalog_fixture;
use crate::tests::discovery_fixture as discovery;
#[path = "../support/lineage_process.rs"]
mod process;

#[test]
fn exits_before_content_seal_and_before_case_commit_replay_without_visible_facts() {
    for phase in ["before_seal", "after_seal", "before_case_commit"] {
        process::accept(phase);
    }
}

#[test]
fn committed_manifest_recovers_its_original_receipt_and_idempotent_fact_versions() {
    process::accept("after_case_commit");
}

#[test]
fn changed_source_defers_its_pending_lineage_without_inventing_current_proof() {
    process::accept("replaced_source");
}

#[test]
fn process_exit_inside_final_projection_transaction_retains_exact_committed_pages() {
    process::generated_projection_exit();
}

#[test]
#[ignore = "exercises the full production lease on a multi-volume input"]
fn production_lease_preserves_committed_projection_pages() {
    process::accept("during_projection");
}

#[test]
fn projection_page_failure_reuses_the_original_page_and_releases_prefetch_resources() {
    process::accept("page_failure");
}

#[test]
fn first_page_cpu_contention_does_not_strand_a_publication_lease() {
    process::accept("first_page_busy");
}

#[test]
#[ignore = "executed by lineage process acceptance"]
fn lineage_process_worker() {
    process::worker();
}
