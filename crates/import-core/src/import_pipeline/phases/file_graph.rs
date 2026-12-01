use evidence_access::file_service;

use crate::import_pipeline::context::ImportJobContext;

pub(crate) fn populate_file_graph(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
    stats: &mut file_service::EnumerationStats,
) {
    let Some(source_conn) = ctx.source_conn else {
        return;
    };
    if let Err(error) = super::super::profile::measure_optional(
        ctx.profiler.as_ref(),
        transport::dto::import_benchmark::ImportBenchmarkPhaseDto::Graph,
        || file_service::populate_file_graph_for_data_source(source_conn, &data_source.id),
    ) {
        let warning = format!("Graph population warning: {error}");
        tracing::warn!(%warning, "Failed to populate file graph after enumeration");
        stats.warnings.push(warning);
        ctx.counts.add_warnings(1);
    }
}
