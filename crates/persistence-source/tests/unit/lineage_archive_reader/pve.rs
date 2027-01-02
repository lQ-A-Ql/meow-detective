use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};

use domain::{structure::SourceRevisionRef, CaseId};
use persistence_sqlite::{
    repositories::{DataSourceRepo, EvidenceLineageRepo},
    CaseReadSession,
};

#[test]
#[ignore = "requires a completed six-member PVE import and Ready-source replay"]
fn retained_pve_rbd_replay_proves_file_parents_from_the_verified_prefix() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").unwrap());
    assert!(root.is_absolute());
    let session = CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseId("pve-cluster-import-regression".into());
    let sources = DataSourceRepo::new(&session).find_by_case(&case).unwrap();
    let mut images = sources.iter().filter(|item| item.name == "vm-100-disk-0");
    let image = images.next().unwrap();
    assert!(images.next().is_none());
    let source = SourceRevisionRef {
        case_id: case.0,
        source_id: image.id.0.clone(),
        revision: 1,
    };
    let mut history = EvidenceLineageRepo::new(&session)
        .archives_for_source(
            &source.case_id,
            &source.source_id,
            source.revision,
            u64::MAX,
        )
        .unwrap();
    let target = history.pop().unwrap();
    assert_eq!(target.seal.kind, "native-processing");
    assert_eq!(target.seal.count, 296_382);
    assert_eq!(history.len(), 5);
    assert!(history.iter().all(|entry| entry.sequence < target.sequence));

    let reader = super::open(&root).unwrap();
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let lookup = reader.prepare_lookup(&history, &cancel).unwrap();
    let prepared = started.elapsed();
    let started = Instant::now();
    let (_, mut files) = lookup
        .prepare_reference_lookup(&source, &history, &cancel)
        .unwrap();
    let scope_time = started.elapsed();
    let mut parent_time = std::time::Duration::ZERO;
    let mut subject_time = std::time::Duration::ZERO;
    let mut verified_parents = 0;
    let mut verified_subjects = 0;
    let start = Instant::now();
    let records = reader
        .start_verification(&target.seal)
        .unwrap()
        .advance(
            &cancel,
            None,
            &mut |parents| {
                let start = Instant::now();
                let ids = parents
                    .iter()
                    .map(|parent| parent.canonical_id_str().to_owned())
                    .collect::<Vec<_>>();
                let found = files(&ids)?;
                let answers = parents
                    .iter()
                    .map(|parent| found[parent.canonical_id_str()].matches(parent))
                    .collect::<Vec<_>>();
                assert!(answers.iter().all(|&matched| matched));
                verified_parents += parents.len();
                parent_time += start.elapsed();
                Ok(answers)
            },
            &mut |subjects| {
                let start = Instant::now();
                let ids = subjects
                    .iter()
                    .map(|subject| subject.canonical_id_str().to_owned())
                    .collect::<Vec<_>>();
                let found = lookup.inspect_subjects(&source.case_id, &source, &ids)?;
                for &subject in subjects {
                    let inspected = &found[subject.canonical_id_str()];
                    assert_eq!(inspected.matched_reference.as_ref(), Some(subject));
                    assert!(inspected
                        .outputs
                        .iter()
                        .all(|output| output.ledger_sequence < target.sequence));
                }
                verified_subjects += subjects.len();
                subject_time += start.elapsed();
                Ok(found)
            },
        )
        .unwrap()
        .unwrap();
    let verification = start.elapsed();
    let records = records.processing.unwrap();
    let mut visited = 0;
    records
        .visit_batches(&mut |rows| {
            for record in rows {
                assert_eq!(record.historical_parents, &[true]);
                assert!(record.historical_outputs.is_some());
                visited += 1;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(visited, target.seal.count);
    assert_eq!(verified_parents, visited as usize);
    assert_eq!(verified_subjects, visited as usize);
    eprintln!(
        "PVE RBD facts={visited} prepare={prepared:?} scope={scope_time:?} \
         verification={verification:?} parents={parent_time:?} subjects={subject_time:?}"
    );
}
