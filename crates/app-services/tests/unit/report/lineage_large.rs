use super::lineage::{register_report, report_facts};
use super::*;
use domain::evidence_lineage::{AssertionSemanticVersion, EvidenceKind, EvidenceRef};
use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;

fn write_history(root: &std::path::Path, count: usize) {
    let directory = root.join("Users/Alice/AppData/Local/Google/Chrome/User Data/Default");
    std::fs::create_dir_all(&directory).unwrap();
    let mut database = rusqlite::Connection::open(directory.join("History")).unwrap();
    database.execute_batch(
        "CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_time INTEGER);
         CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER);",
    ).unwrap();
    let tx = database.transaction().unwrap();
    for index in 1..=count {
        let timestamp = 13_348_540_800_000_000i64 + index as i64;
        tx.execute(
            "INSERT INTO urls VALUES(?1,?2,'report visit',1,?3)",
            rusqlite::params![
                index as i64,
                format!("https://report.example/{index}"),
                timestamp
            ],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO visits VALUES(?1,?1,?2)",
            rusqlite::params![index as i64, timestamp],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

fn sqlite_operations(connection: &mut rusqlite::Connection) -> Arc<std::sync::atomic::AtomicU64> {
    let count = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counter = count.clone();
    connection
        .progress_handler(
            1,
            Some(move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
    count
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
        let mut connection = active.connection().unwrap();
        let selected = request(&active.meta, ReportFormatDto::Json);
        let id = uuid::Uuid::new_v4().to_string();
        register_report(&connection, &selected, &id);
        let mut lineage =
            super::super::lineage::ReportLineage::new(&active.case_root.join("reports"), &id)
                .unwrap();
        let cancel = AtomicBool::new(false);
        let document = super::super::document::load(
            &ReportExportContext {
                connection: &connection,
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
        let operations = sqlite_operations(&mut connection);
        let tx = rusqlite::Transaction::new_unchecked(
            &connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .unwrap();
        let (tx, roots) = lineage
            .publish(
                tx,
                &ReportExportContext {
                    connection: &connection,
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
            .unwrap();
        tx.commit().unwrap();
        connection
            .progress_handler(0, None::<fn() -> bool>)
            .unwrap();
        observations.push((
            page_count,
            operations.load(std::sync::atomic::Ordering::Relaxed),
        ));
        assert_eq!(roots.len(), 1);
        let facts = report_facts(&connection, &id);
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
            persistence_sqlite::repositories::ledger_repo::LedgerRepo::new(&connection)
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
                    testing::builders::registry::synthetic_software_hive(),
                )
                .unwrap();
            } else {
                write_history(path, 5);
            }
        });
        let connection = active.connection().unwrap();
        let mut selected = request(&active.meta, ReportFormatDto::Json);
        selected.scope.operating_system = false;
        let exported = export_report_for_case(ReportExportContext {
            connection: &connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &selected,
            cancel: &AtomicBool::new(false),
        })
        .unwrap();
        let facts = report_facts(&connection, &exported.id);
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
            assert!(EvidenceLineageRepo::new(&connection)
                .availability(&EvidenceRef::assertion(root.identity().clone()).unwrap())
                .unwrap()
                .is_available());
        }
    }
}
