use super::*;

#[test]
fn audit_attempt_failure_prevents_dispatch() {
    let result: Result<(), _> = with_task_audit(
        || Err(CommandError::internal("audit unavailable")),
        || panic!("must not dispatch an unaudited task"),
        |_| panic!("no dispatch outcome to audit"),
    );
    assert!(result.is_err());
}

#[test]
fn audit_outcome_failure_preserves_an_accepted_job() {
    let result = with_task_audit(
        || Ok(()),
        || Ok("accepted-job"),
        |outcome| {
            assert_eq!(outcome.as_ref().unwrap(), &"accepted-job");
            Err(CommandError::internal("audit unavailable"))
        },
    );
    assert_eq!(result.unwrap(), "accepted-job");
}
