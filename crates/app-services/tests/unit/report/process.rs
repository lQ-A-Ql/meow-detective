use super::*;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Serialize, Deserialize)]
struct Scenario {
    root: PathBuf,
    case: domain::CaseMeta,
}

fn child(path: &Path, phase: &str) -> std::process::ExitStatus {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "report::tests::process::report_process_worker",
            "--ignored",
            "--nocapture",
        ])
        .env("FORENSICS_REPORT_PROCESS_SCENARIO", path)
        .env("FORENSICS_REPORT_PROCESS_PHASE", phase)
        .status()
        .unwrap()
}

#[test]
fn report_process_exits_preserve_only_committed_files_facts_and_audit() {
    for phase in [
        "after_render",
        "after_file_publish",
        "during_completion",
        "after_completion",
    ] {
        let (_root, active) = imported_case();
        let connection = active.connection().unwrap();
        for source in DataSourceRepo::new(&connection)
            .find_by_case(&active.meta.id)
            .unwrap()
        {
            drop(
                persistence_source::runtime::close_source_store(&active.case_root, &source.id.0)
                    .unwrap(),
            );
        }
        let path = active.case_root.join("report-process.json");
        std::fs::write(
            &path,
            serde_json::to_vec(&Scenario {
                root: active.case_root.clone(),
                case: active.meta.clone(),
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(child(&path, phase).code(), Some(73), "{phase}");
        let running = phase != "after_completion";
        let before = get_report_history(&connection, &active.meta.id.0).unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(
            before[0].status,
            if running {
                ReportStatusDto::Running
            } else {
                ReportStatusDto::Completed
            }
        );
        assert!(child(&path, "recover").success());
        assert!(child(&path, "recover").success());
        let after = get_report_history(&connection, &active.meta.id.0).unwrap();
        assert_eq!(
            after[0].status,
            if running {
                ReportStatusDto::Failed
            } else {
                ReportStatusDto::Completed
            }
        );
        let facts:u64=connection.query_row(
            "SELECT count(*) FROM provenance_assertion_versions WHERE json_extract(version_json,'$.definition.subject.reportId')=?1",
            [&after[0].id],|row|row.get(0),
        ).unwrap();
        let audit: u64 = connection
            .query_row(
                "SELECT count(*) FROM audit_log WHERE action='report.generate' AND resource_id=?1",
                [&after[0].id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(audit, u64::from(!running));
        assert_eq!(facts > 0, !running);
        assert_eq!(
            active
                .case_root
                .join("reports")
                .join(&after[0].file_name)
                .exists(),
            !running
        );
        assert_eq!(
            std::fs::read_dir(active.case_root.join("reports"))
                .unwrap()
                .count(),
            usize::from(!running)
        );
    }
}

#[test]
#[ignore = "executed by report process acceptance"]
fn report_process_worker() {
    let path = PathBuf::from(std::env::var_os("FORENSICS_REPORT_PROCESS_SCENARIO").unwrap());
    let scenario: Scenario = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let phase = std::env::var("FORENSICS_REPORT_PROCESS_PHASE").unwrap();
    let connection = persistence_sqlite::open_existing(&scenario.root.join("app.db")).unwrap();
    if phase == "recover" {
        let active = case_service::open_case(&scenario.root).unwrap();
        drop(active);
        return;
    }
    connection
        .create_scalar_function(
            "end_report_process",
            0,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            |_| -> rusqlite::Result<i64> { std::process::exit(73) },
        )
        .unwrap();
    let trigger=match phase.as_str() {
        "after_render"=>"CREATE TEMP TRIGGER exit_report AFTER UPDATE ON reports WHEN NEW.progress=90 BEGIN SELECT end_report_process(); END;",
        "after_file_publish"=>"CREATE TEMP TRIGGER exit_report BEFORE INSERT ON provenance_assertion_versions WHEN json_extract(NEW.version_json,'$.definition.subject.kind')='report' BEGIN SELECT end_report_process(); END;",
        "during_completion"=>"CREATE TEMP TRIGGER exit_report AFTER UPDATE ON reports WHEN NEW.status='completed' BEGIN SELECT end_report_process(); END;",
        "after_completion"=>"",
        _=>panic!("unknown phase"),
    };
    connection.execute_batch(trigger).unwrap();
    let selected = request(&scenario.case, ReportFormatDto::Json);
    export_report_for_case(ReportExportContext {
        connection: &connection,
        case: &scenario.case,
        case_root: &scenario.root,
        request: &selected,
        cancel: &AtomicBool::new(false),
    })
    .unwrap();
    assert_eq!(phase, "after_completion");
    std::process::exit(73);
}
