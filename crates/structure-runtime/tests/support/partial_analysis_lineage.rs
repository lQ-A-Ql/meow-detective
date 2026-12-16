use domain::{
    evidence_lineage::{EvidenceRef, LineageDirection, ReceiptRef},
    structure::SourceCaptureRef,
};
use persistence_source::analysis_results::AnalysisResult;
use persistence_sqlite::repositories::AdjacencyQuery;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::LineagePageRequest;

pub fn assert_failed_file_preserves_namespace(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    capture: &SourceCaptureRef,
    analysis: &AnalysisResult,
) {
    assert!(analysis.output["counts"]["failedInputs"].as_u64().unwrap() > 0);
    let native =
        persistence_source::runtime::open_source_read_only(root, &capture.source.source_id)
            .unwrap();
    let snapshot = native.snapshot();
    let catalog = native.catalog_handle(&capture.source.source_id).unwrap();
    let page = catalog
        .catalog_list_all(
            &catalog.snapshot(),
            &capture.source.source_id,
            None,
            persistence_source::store::ScanDirection::Forward,
            32,
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    let bad = page
        .records
        .iter()
        .find(|file| file.name == "wtmp")
        .unwrap();
    let generation = ReceiptRef::from_snapshot(&analysis.receipt)
        .unwrap()
        .generation()
        .clone();
    let subject = EvidenceRef::file(generation, domain::FileEntryId(bad.id.clone())).unwrap();
    let repo = EvidenceLineageRepo::new(connection);
    let lineage_snapshot = repo.snapshot(&capture.source.case_id).unwrap();
    let page = repo
        .adjacent(&AdjacencyQuery {
            subject: &subject,
            direction: LineageDirection::Reverse,
            relations: &[],
            snapshot: &lineage_snapshot,
            page: LineagePageRequest::default(),
        })
        .unwrap();
    assert!(!page.items.is_empty());
    let mut namespace_records = 0;
    for link in page.items {
        let fact = repo
            .version(&capture.source.case_id, link.assertion.version_id())
            .unwrap()
            .unwrap();
        if fact.version.definition().predicate == "native-namespace-record" {
            let assertion = EvidenceRef::assertion(link.assertion).unwrap();
            assert!(repo.availability(&assertion).unwrap().is_available());
            namespace_records += 1;
        }
    }
    assert_eq!(namespace_records, 1);
    let mut cursor = None;
    let mut good = 0;
    loop {
        let page = native
            .artifact_list_by_source_bounded(
                &snapshot,
                &capture.source.source_id,
                cursor.as_deref(),
                4,
                1024 * 1024,
            )
            .unwrap();
        for record in page.records {
            assert_ne!(record.source_object_id.as_deref(), Some(bad.id.as_str()));
            good += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert!(good > 0);
}
