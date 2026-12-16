use analysis_core::analysis_service::{AnalysisBaseline, AnalysisServiceError};

use super::bound_analysis::PreparedAnalysis;

impl PreparedAnalysis<'_> {
    pub fn baseline(&self) -> Result<AnalysisBaseline, AnalysisServiceError> {
        AnalysisBaseline::resolve(
            &*self.case,
            self.root,
            &self.scope,
            &std::sync::atomic::AtomicBool::new(false),
        )
    }
}
