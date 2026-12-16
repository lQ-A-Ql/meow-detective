use super::*;

#[test]
fn recovery_execution_validation_uses_only_the_original_manifest_link() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "bounded-recovery-publication");
    let repository = StructureRunRepo::new(&fixture.connection);
    let previous = repository
        .get(&RunKey {
            case_id: "case-a".into(),
            run_id: projection.link.run_id().into(),
        })
        .unwrap()
        .unwrap()
        .registration
        .owner;
    repository
        .transition(&previous, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: previous.key.clone(),
        attempt_id: "next-recovery-attempt".into(),
        owner_id: "next-recovery-owner".into(),
    };
    repository
        .retry(&previous, RunState::Interrupted, &next)
        .unwrap();
    repository
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    let initial = publication_operations(&mut fixture, &projection, "first-recovered-fact");
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let mut authority = EvidenceLineageRepo::new(transaction)
                .projection_execution_authority(transaction, &projection.claim, 102, None)
                .unwrap();
            for position in 0..256 {
                let version = fixture
                    .facts
                    .fact(&format!("recovered-fact-{position}"), Confidence::Candidate);
                projection
                    .publish(transaction, &version, &mut authority)
                    .unwrap();
            }
            drop(authority);
            Ok(())
        })
        .unwrap();
    let later = publication_operations(&mut fixture, &projection, "last-recovered-fact");
    assert!(later <= initial + 512, "initial={initial}, later={later}");
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

fn publication_operations(
    fixture: &mut Fixture,
    projection: &ProjectionFixture,
    name: &str,
) -> u64 {
    let counter = super::super::query_efficiency::begin_counting(&mut fixture.connection);
    let version = fixture.facts.fact(name, Confidence::Candidate);
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let mut authority = EvidenceLineageRepo::new(transaction)
                .projection_execution_authority(transaction, &projection.claim, 103, None)
                .unwrap();
            projection
                .publish(transaction, &version, &mut authority)
                .unwrap();
            drop(authority);
            Ok(())
        })
        .unwrap();
    super::super::query_efficiency::finish_counting(&mut fixture.connection, &counter)
}
