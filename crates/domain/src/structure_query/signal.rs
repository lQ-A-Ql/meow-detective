use super::{request::text, RunQueryInputError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunSignalScope {
    Run,
    Activity {
        work_key: String,
        subject_id: String,
        target_id: Option<String>,
    },
    Target {
        target_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSignal {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub attempt_number: u32,
    pub sequence: u64,
    pub scope: RunSignalScope,
}

impl RunSignal {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")?;
        text(&self.attempt_id, "attempt_id")?;
        if self.attempt_number == 0 || self.sequence == 0 {
            return Err(RunQueryInputError::Field("event_sequence"));
        }
        match &self.scope {
            RunSignalScope::Run => Ok(()),
            RunSignalScope::Target { target_id } => text(target_id, "target_id"),
            RunSignalScope::Activity {
                work_key,
                subject_id,
                target_id,
            } => {
                text(work_key, "work_key")?;
                text(subject_id, "subject_id")?;
                if let Some(target_id) = target_id {
                    text(target_id, "target_id")?;
                }
                Ok(())
            }
        }
    }
}
