pub struct SourceQuery {
    pub case_id: String,
    pub data_source_id: crate::DataSourceId,
}

pub struct SourcePageQuery {
    pub source: SourceQuery,
    pub offset: u64,
    pub limit: u32,
}

pub struct PluginFamilyQuery {
    pub page: SourcePageQuery,
    pub plugin_id: String,
    pub family: String,
}

pub struct EvtxQuery {
    pub page: SourcePageQuery,
    pub view: Option<super::EvtxEventViewDto>,
}
