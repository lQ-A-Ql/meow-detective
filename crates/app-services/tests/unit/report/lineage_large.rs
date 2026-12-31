use super::lineage::{register_report, report_facts};
use super::*;
use domain::evidence_lineage::{AssertionSemanticVersion, EvidenceKind, EvidenceRef};
use persistence_sqlite::repositories::EvidenceLineageRepo;

fn write_history(root: &std::path::Path, count: usize) {
    let directory = root.join("Users/Alice/AppData/Local/Google/Chrome/User Data/Default");
    std::fs::create_dir_all(&directory).unwrap();
    let urls = (1..=count)
        .map(|index| format!("https://report.example/{index}"))
        .collect::<Vec<_>>();
    crate::tests::chromium_history::write_history(
        &directory.join("History"),
        &urls,
        "report visit",
        13_348_540_800_000_001,
    );
}

fn page_chain(pages: &[AssertionSemanticVersion]) {
    let mut previous = None;
    for page in pages {
        let assertions = page
            .definition()
            .fixed_inputs
            .iter()
            .filter_map(EvidenceRef::assertion_identity)
            .collect::<Vec<_>>();
        assert_eq!(assertions.len(), 1 + usize::from(previous.is_some()));
        if let Some(previous) = &previous {
            assert!(assertions.contains(&previous));
        }
        assert!(
            page.definition().payload["records"]
                .as_array()
                .unwrap()
                .len()
                <= 128
        );
        previous = Some(page.identity().clone());
    }
}

#[test]
fn confirmed_multi_page_reports_publish_with_linear_sqlite_work() {
    let mut observations = Vec::new();
    for page_count in [8, 16, 32, 49] {
        let records = page_count * 128;
        let (_root, active) = imported_case_with_evidence(1, |path, _| {
            write_history(path, records);
        });
        let mut connection = active.write_session().unwrap();
        let selected = request(&active.meta, ReportFormatDto::Json);
        let id = uuid::Uuid::new_v4().to_string();
        register_report(&*connection, &selected, &id);
        let mut lineage =
            super::super::lineage::ReportLineage::new(&active.case_root.join("reports"), &id)
                .unwrap();
        let cancel = AtomicBool::new(false);
        let document = super::super::document::load(
            &ReportReadContext {
                connection: connection.read(),
                case: &active.meta,
                case_root: &active.case_root,
                request: &selected,
                cancel: &cancel,
            },
            Some((&id, &mut lineage)),
        )
        .unwrap();
        assert_eq!(
            document.sources[0].summary.browsers.record_count,
            records as u64
        );
        let operations = fixtures::observe_publication_work(&mut connection).unwrap();
        let roots = connection
            .with_immediate_tx(|tx| {
                lineage.publish(
                    tx,
                    &ReportReadContext {
                        connection: tx.read(),
                        case: &active.meta,
                        case_root: &active.case_root,
                        request: &selected,
                        cancel: &cancel,
                    },
                    &id,
                    10,
                    &"a".repeat(64),
                    &document,
                )
            })
            .unwrap();
        fixtures::stop_observing_publication_work(&mut connection).unwrap();
        observations.push((
            page_count,
            operations.load(std::sync::atomic::Ordering::Relaxed),
        ));
        assert_eq!(roots.len(), 1);
        let facts = report_facts(&*connection, &id);
        let pages = facts
            .iter()
            .filter(|fact| fact.definition().predicate == "report-input-page")
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(pages.len(), page_count);
        page_chain(&pages);
        assert_eq!(
            pages
                .iter()
                .flat_map(|page| &page.definition().fixed_inputs)
                .filter(|input| input.kind() == EvidenceKind::Artifact)
                .count(),
            records
        );
        assert!(
            persistence_sqlite::repositories::LedgerRepo::new(&*connection)
                .verify(Some(&active.meta.id.0))
                .unwrap()
                .valid
        );
    }
    for pair in observations.windows(2) {
        let (pages, operations) = pair[0];
        let (next_pages, next_operations) = pair[1];
        assert!(
            next_operations * (pages as u64) * 4 <= operations * (next_pages as u64) * 5,
            "publication growth={observations:?}",
        );
    }
}

#[test]
fn mixed_empty_report_sources_preserve_source_order_and_complete_all_roots() {
    for empty_first in [true, false] {
        let (_root, active) = imported_case_with_evidence(2, |path, index| {
            if (index == 0) == empty_first {
                std::fs::create_dir_all(path.join("Windows/System32/config")).unwrap();
                std::fs::write(
                    path.join("Windows/System32/config/SOFTWARE"),
                    testing::builders::synthetic_software_hive(),
                )
                .unwrap();
            } else {
                write_history(path, 5);
            }
        });
        let mut connection = active.write_session().unwrap();
        let mut selected = request(&active.meta, ReportFormatDto::Json);
        selected.scope.operating_system = false;
        let exported = export_report_for_case(ReportExportContext {
            connection: &mut connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &selected,
            cancel: &AtomicBool::new(false),
        })
        .unwrap();
        let facts = report_facts(&*connection, &exported.id);
        assert_eq!(
            facts
                .iter()
                .filter(|fact| fact.definition().predicate == "report-input-page")
                .count(),
            1
        );
        assert_eq!(
            facts
                .iter()
                .filter(|fact| fact.definition().predicate == "report-document")
                .count(),
            2
        );
        for root in facts
            .iter()
            .filter(|fact| fact.definition().predicate == "report-document")
        {
            assert!(EvidenceLineageRepo::new(&*connection)
                .availability(&EvidenceRef::assertion(root.identity().clone()).unwrap())
                .unwrap()
                .is_available());
        }
    }
}
