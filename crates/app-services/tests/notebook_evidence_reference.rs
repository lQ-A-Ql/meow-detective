#[path = "support/evidence_case.rs"]
mod fixture;
#[path = "support/timeline_projection.rs"]
mod timeline_projection;

use app_services::investigation as notebook_service;
use app_services::investigation::NotebookError;
use domain::error::ServiceErrorCategory;
use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    notebook::CitationTarget,
};
use persistence_sqlite::repositories::NotebookRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

#[test]
fn notebook_citations_keep_full_file_identity_and_reject_changed_inputs() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| {
            for source in ["source-a", "source-b"] {
                let path = case.temp.path().join(source);
                std::fs::create_dir(&path).unwrap();
                std::fs::write(path.join("same.txt"), source.as_bytes()).unwrap();
                let source_connection = case.building_source(
                    connection,
                    source,
                    &path,
                    domain::DataSourceKind::LogicalDirectory,
                );
                fixture::entry(
                    &source_connection,
                    source,
                    "same",
                    "same.txt",
                    source.len() as u64,
                );
            }
            let first = case.file_reference(connection, "ds:source-a:same");
            let second = case.file_reference(connection, "ds:source-b:same");
            let note = notebook_service::create_entry(
                connection,
                &case.active.meta.id.0,
                "examiner",
                &domain::NotebookEntryType::Finding,
                "File evidence",
                "",
                &[],
                &domain::EntryStatus::Draft,
                None,
            )
            .unwrap();
            for reference in [&first, &second] {
                let citation = notebook_service::add_citation(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id.0,
                    &note.id,
                    CitationTarget::Evidence(reference.clone()),
                    "File",
                    Some(""),
                )
                .unwrap();
                assert_eq!(citation.target, CitationTarget::Evidence(reference.clone()));
            }
            assert_ne!(first, second);
            let different_generation = EvidenceRef::file(
                GenerationRef::new(first.source().unwrap().clone(), "different-catalog").unwrap(),
                domain::FileEntryId("same".into()),
            )
            .unwrap();
            let invalid = notebook_service::add_citation(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                &note.id,
                CitationTarget::Evidence(different_generation),
                "Changed",
                None,
            );
            assert!(matches!(invalid, Err(NotebookError::EvidenceChanged)));
            let mut foreign = first.source().unwrap().clone();
            foreign.case_id = "other-case".into();
            let foreign = EvidenceRef::file(
                GenerationRef::new(foreign, "catalog").unwrap(),
                domain::FileEntryId("same".into()),
            )
            .unwrap();
            assert!(matches!(
                notebook_service::add_citation(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id.0,
                    &note.id,
                    CitationTarget::Evidence(foreign),
                    "Foreign",
                    None
                ),
                Err(NotebookError::WrongCase)
            ));
            SourceRevisionRepo::new(&*connection)
                .bind(
                    &case.active.meta.id.0,
                    "source-a",
                    &domain::structure::SourceRevisionContent::observed(
                        domain::structure::AcquisitionId::new("later-acquisition").unwrap(),
                        0,
                        None,
                    ),
                    true,
                )
                .unwrap();
            let stale = notebook_service::add_citation(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                &note.id,
                CitationTarget::Evidence(first.clone()),
                "Stale",
                None,
            )
            .unwrap_err();
            assert_eq!(stale.code(), Some("EVIDENCE_BINDING_CHANGED"));
            let stored = NotebookRepo::new(&*connection)
                .list_citations_for_entry(&note.id)
                .unwrap();
            assert_eq!(stored.len(), 2);
            assert!(stored
                .iter()
                .any(|citation| citation.target == CitationTarget::Evidence(first.clone())));
            assert!(stored
                .iter()
                .any(|citation| citation.target == CitationTarget::Evidence(second.clone())));
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn notebook_citations_keep_artifact_and_timeline_record_generations() {
    use persistence_source::repositories::ArtifactRepo;
    use persistence_source::repositories::TimelineRepo;
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| {
            let path = case.temp.path().join("results");
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("evidence.txt"), b"evidence").unwrap();
            let source = case.building_source(
                connection,
                "source",
                &path,
                domain::DataSourceKind::LogicalDirectory,
            );
            let mut artifact = domain::Artifact {
                id: domain::ArtifactId("record".into()),
                family: "EventLog".into(),
                title: "First artifact".into(),
                summary: String::new(),
                source_object_id: None,
                extractor_id: None,
                extractor_version: None,
                confidence: None,
                source_attribution: None,
                created_at: chrono::Utc::now(),
                attrs: Default::default(),
            };
            let mut event = domain::TimelineEvent {
                id: domain::TimelineEventId("record".into()),
                source_object_id: "file".into(),
                event_type: "FILE_MODIFIED".into(),
                timestamp: chrono::Utc::now(),
                title: "First event".into(),
                description: String::new(),
                parser_id: None,
                parser_version: None,
                confidence: None,
                source_attribution: None,
                attrs: Default::default(),
            };
            ArtifactRepo::new(&source)
                .insert_batch(&[artifact.clone()], &case.active.meta.id.0, "source")
                .unwrap();
            TimelineRepo::new(&source)
                .insert_batch_with_case(&[event.clone()], &case.active.meta.id.0)
                .unwrap();
            fixture::entry(&source, "source", "file", "evidence.txt", 8);
            let store =
                persistence_source::runtime::require_source_store_for_write(&source).unwrap();
            timeline_projection::mark_complete(&store, "source", 1);
            let artifacts = app_services::analysis::get_artifact_rows_page_for_case(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                None,
                0,
                1,
            )
            .unwrap();
            let events = app_services::analysis::query_timeline_for_case(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                0,
                1,
            )
            .unwrap();
            let artifact_reference = artifacts.items[0].evidence_ref.clone().unwrap();
            let event_reference = events.items[0].evidence_ref.clone().unwrap();
            let note = notebook_service::create_entry(
                connection,
                &case.active.meta.id.0,
                "examiner",
                &domain::NotebookEntryType::Finding,
                "Analysis evidence",
                "",
                &[],
                &domain::EntryStatus::Draft,
                None,
            )
            .unwrap();
            for reference in [&artifact_reference, &event_reference] {
                notebook_service::add_citation(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id.0,
                    &note.id,
                    CitationTarget::Evidence(reference.clone()),
                    "Result",
                    None,
                )
                .unwrap();
            }
            artifact.title = "Replaced artifact".into();
            event.title = "Replaced event".into();
            ArtifactRepo::new(&source)
                .insert_batch(&[artifact], &case.active.meta.id.0, "source")
                .unwrap();
            TimelineRepo::new(&source)
                .insert_batch_with_case(&[event], &case.active.meta.id.0)
                .unwrap();
            for reference in [artifact_reference, event_reference] {
                assert!(notebook_service::add_citation(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id.0,
                    &note.id,
                    CitationTarget::Evidence(reference),
                    "Changed result",
                    None
                )
                .is_err());
            }
            assert_eq!(
                NotebookRepo::new(&*connection)
                    .list_citations_for_entry(&note.id)
                    .unwrap()
                    .len(),
                2
            );
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}
