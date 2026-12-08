use std::sync::{atomic::AtomicBool, Arc};

use super::{AnalysisBaseline, AnalysisSourceReadRuntime};

pub struct AnalysisRequest<'run> {
    pub baseline: &'run AnalysisBaseline,
    pub categories: &'run [&'run str],
    pub runtime: &'run AnalysisSourceReadRuntime,
    pub cancel: Arc<AtomicBool>,
    pub run_id: &'run str,
    pub browser_password: Option<&'run str>,
}
