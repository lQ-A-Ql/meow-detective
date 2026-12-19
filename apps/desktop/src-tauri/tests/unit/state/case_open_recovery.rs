use super::{retain_pending_recovery, ActiveCaseIdentity, OpenRecovery};

fn active(session: &str) -> ActiveCaseIdentity {
    ActiveCaseIdentity {
        case_id: "case".into(),
        session_id: session.into(),
        case_root: "case-root".into(),
    }
}

#[test]
fn open_recovery_retries_only_failed_steps() {
    let session = active("session-a");
    let mut pending = vec![OpenRecovery::Projection, OpenRecovery::Search];
    let (mut projection, mut search) = (0, 0);
    for _ in 0..2 {
        retain_pending_recovery(&mut pending, &session, Some(&session), |step| match step {
            OpenRecovery::Projection => {
                projection += 1;
                true
            }
            OpenRecovery::Search => {
                search += 1;
                search == 2
            }
            _ => panic!("unexpected recovery step"),
        });
    }
    assert_eq!((projection, search), (1, 2));
    assert!(pending.is_empty());
}

#[test]
fn open_recovery_does_not_retry_after_reopening_same_case() {
    let original = active("session-a");
    let reopened = active("session-b");
    let mut pending = vec![OpenRecovery::Search];
    retain_pending_recovery(&mut pending, &original, Some(&original), |_| false);
    assert_eq!(pending.len(), 1);

    retain_pending_recovery(&mut pending, &original, Some(&reopened), |_| {
        panic!("stale recovery step ran")
    });
    assert!(pending.is_empty());
}
