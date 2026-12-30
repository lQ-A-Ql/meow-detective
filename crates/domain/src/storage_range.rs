use crate::{
    structure::{ByteRange, ReadOperationPlan, SourceRevisionRef},
    DataSourceId,
};

#[derive(Debug, Clone)]
pub struct StorageRangeRequest {
    pub source_id: DataSourceId,
    pub revision: u64,
    pub range: ByteRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRangePlan {
    pub source: SourceRevisionRef,
    pub plan: ReadOperationPlan,
    pub domains: Option<crate::structure::RangeDomains>,
}
