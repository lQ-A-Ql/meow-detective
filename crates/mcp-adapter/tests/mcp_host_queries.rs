use analysis_core::analysis_service::AnalysisSourceReadRuntime;
use app_services::cases as case_service;
use domain::mcp::{HostPolicy, ToolAccess};
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use mcp_adapter::{
    execute_analysis_tool, execute_tool, tool_catalog, validate_settings,
    McpHostAnalysisQueryContext, McpHostQueryContext, McpHostServiceError,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::CaseReadAccess;
use serde_json::json;

fn workspace() -> tempfile::TempDir {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/mcp-host-queries");
    std::fs::create_dir_all(&directory).unwrap();
    tempfile::tempdir_in(directory).unwrap()
}

#[test]
fn current_case_sources_and_details_share_real_service_queries_with_no_host_path() {
    let temporary = workspace();
    let case = case_service::create_case(temporary.path(), "MCP Query", None).unwrap();
    let conn = case.write_session().unwrap();
    let source = DataSource {
        id: DataSourceId("source-mcp".into()),
        name: "Evidence".into(),
        kind: DataSourceKind::E01,
        source_path: temporary.path().join("private-evidence.E01"),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
    storage.last_error = Some("C:\\private\\secret.E01".into());
    DataSourceRepo::new(&*conn)
        .insert_with_storage(&case.meta.id, &source, &storage)
        .unwrap();
    let context = || {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            conn.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap()
    };
    let current = execute_tool(context(), "forensics.get_current_case", &json!({})).unwrap();
    assert_eq!(current["id"], case.meta.id.0);
    let sources = execute_tool(context(), "forensics.list_data_sources", &json!({})).unwrap();
    assert_eq!(sources[0]["id"], "source-mcp");
    assert_eq!(sources[0]["importState"], "pending");
    assert!(sources[0].get("sourcePath").is_none());
    assert!(!sources.to_string().contains("private"));
    let detail = execute_tool(
        context(),
        "forensics.get_data_source",
        &json!({"dataSourceId":"source-mcp"}),
    )
    .unwrap();
    assert_eq!(detail, sources[0]);
    let missing = execute_tool(
        context(),
        "forensics.get_data_source",
        &json!({"dataSourceId":"outside-case"}),
    )
    .unwrap_err();
    assert!(matches!(missing, McpHostServiceError::NotFoundDetail(_)));
    for (name, args) in [
        ("forensics.list_plugin_modules", json!({})),
        (
            "forensics.get_plugin_module",
            json!({"dataSourceId":"source-mcp"}),
        ),
        (
            "forensics.get_current_case",
            json!({"caseRoot":"arbitrary"}),
        ),
        ("forensics.get_data_source", json!({"dataSourceId":[] })),
    ] {
        assert!(matches!(
            execute_tool(context(), name, &args),
            Err(McpHostServiceError::Invalid(_))
        ));
    }
    let error = execute_tool(
        context(),
        "forensics.list_plugin_modules",
        &json!({"dataSourceId":"outside-case"}),
    )
    .unwrap_err();
    assert!(!error.to_string().contains("outside-case"));
}

#[test]
fn host_catalog_is_complete_and_policy_validation_rejects_unknown_tools() {
    let catalog = tool_catalog();
    let names = catalog
        .iter()
        .map(|tool| tool.name.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names.len(), catalog.len());
    for name in [
        "forensics.get_analysis_system_info",
        "forensics.get_file_classification_board",
        "forensics.get_event_log_events",
        "forensics.get_plugin_family_entries",
        "forensics.get_case_overview",
        "forensics.get_correlation_snapshot",
        "forensics.get_timeline_events",
        "forensics.get_timeline_event",
        "forensics.get_timeline_facets",
        "forensics.search_files",
        "forensics.get_content_index_coverage",
        "forensics.extract_file",
        "forensics.read_file",
        "forensics.close_file",
        "forensics.analyze_image_steg",
        "forensics.open_registry_hive",
        "forensics.query_graph",
        "forensics.get_provenance_chain",
        "forensics.list_jobs",
        "forensics.get_job",
        "forensics.get_task",
        "forensics.cancel_job",
        "forensics.start_content_index",
        "forensics.list_report_templates",
        "forensics.get_report_history",
        "forensics.start_report_export",
        "forensics.get_mcp_metrics",
        "forensics.list_linux_services",
        "forensics.list_docker_containers",
        "forensics.list_docker_images",
    ] {
        assert!(catalog.iter().any(|tool| tool.name == name), "{name}");
    }
    for tool in &catalog {
        if !matches!(
            tool.name.as_str(),
            "forensics.read_file" | "forensics.close_file"
        ) {
            let constraint = &tool.input_schema["additionalProperties"];
            assert!(
                constraint == &json!(false) || constraint == &json!({"not":{}}),
                "{} permits unknown fields: {constraint}",
                tool.name,
            );
        }
    }
    assert!(!catalog
        .iter()
        .any(|tool| tool.name == "forensics.start_analysis"));
    let jobs = catalog
        .iter()
        .find(|tool| tool.name == "forensics.list_jobs")
        .unwrap();
    assert_eq!(jobs.output_schema["type"], "array");
    assert_eq!(
        catalog
            .iter()
            .find(|tool| tool.name == "forensics.get_job")
            .unwrap()
            .output_schema["type"],
        "object"
    );
    let metrics = &catalog
        .iter()
        .find(|tool| tool.name == "forensics.get_mcp_metrics")
        .unwrap()
        .output_schema;
    let rss_schema = metrics["properties"]["peakRssMb"]["$ref"]
        .as_str()
        .unwrap()
        .strip_prefix("#/$defs/")
        .unwrap();
    assert_eq!(metrics["$defs"][rss_schema]["type"], "string");
    let reader = catalog
        .iter()
        .find(|tool| tool.name == "forensics.read_file")
        .unwrap();
    assert_eq!(
        reader.input_schema,
        transport::mcp_files::read_request_schema()
    );
    assert_eq!(
        reader.output_schema,
        transport::mcp_files::read_response_schema()
    );
    let closer = catalog
        .iter()
        .find(|tool| tool.name == "forensics.close_file")
        .unwrap();
    assert_eq!(
        closer.input_schema,
        transport::mcp_files::close_request_schema()
    );
    assert_eq!(
        closer.output_schema,
        transport::mcp_files::close_response_schema()
    );
    let extractor = catalog
        .iter()
        .find(|tool| tool.name == "forensics.extract_file")
        .unwrap();
    assert_eq!(extractor.access, ToolAccess::Write);
    assert_eq!(reader.access, ToolAccess::Read);
    let mut settings = HostPolicy {
        enabled: true,
        disabled_tools: [catalog[0].name.clone(), catalog[0].name.clone()]
            .into_iter()
            .collect(),
    };
    validate_settings(&settings).unwrap();
    assert_eq!(settings.disabled_tools.len(), 1);
    settings
        .disabled_tools
        .insert("forensics.arbitrary_execute".into());
    assert!(validate_settings(&settings).is_err());
}

#[test]
fn unregistered_task_call_cannot_create_a_job() {
    let temporary = workspace();
    let case = case_service::create_case(temporary.path(), "MCP Task Admission", None).unwrap();
    let connection = case.write_session().unwrap();
    assert!(app_services::tasks::get_jobs_from_db(&*connection)
        .unwrap()
        .is_empty());
    let context = || {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            connection.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap()
    };
    let result = execute_tool(
        context(),
        "forensics.start_analysis",
        &json!({"dataSourceId":"source", "categories":[]}),
    );
    assert!(matches!(
        result,
        Err(McpHostServiceError::NotFoundDetail(_))
    ));
    assert!(app_services::tasks::get_jobs_from_db(&*connection)
        .unwrap()
        .is_empty());
    assert!(execute_tool(context(), "forensics.get_current_case", &json!({})).is_ok());
}

#[test]
fn job_queries_read_exact_case_job_and_redact_host_detail() {
    let temporary = workspace();
    let case = case_service::create_case(temporary.path(), "MCP Jobs", None).unwrap();
    let conn = case.write_session().unwrap();
    let job_id = JobRepo::new(&*conn)
        .create(&case.meta.id.0, "Content index")
        .unwrap();
    JobRepo::new(&*conn)
        .update_progress(&job_id, 45, r"reading C:\private\evidence")
        .unwrap();
    let context = || {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            conn.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap()
    };

    let list = execute_tool(context(), "forensics.list_jobs", &json!({})).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], job_id.0);
    assert_eq!(list[0]["progress"], 45);
    assert_eq!(list[0]["detail"], "任务详情包含受保护路径");

    let detail = execute_tool(context(), "forensics.get_job", &json!({"jobId":job_id.0})).unwrap();
    assert_eq!(detail["id"], job_id.0);
    assert_eq!(detail["detail"], "任务详情包含受保护路径");
    assert!(matches!(
        execute_tool(context(), "forensics.get_job", &json!({"jobId":"missing"})),
        Err(McpHostServiceError::NotFound)
    ));
    let task_error = execute_tool(
        context(),
        "forensics.get_task",
        &json!({"taskId":"missing"}),
    )
    .unwrap_err();
    assert!(matches!(task_error, McpHostServiceError::NotFound));
    let templates = execute_tool(context(), "forensics.list_report_templates", &json!({})).unwrap();
    assert_eq!(
        templates,
        json!([{
            "id": "report-summary",
            "name": "结构化摘要",
            "formats": ["html", "csv", "json", "markdown"]
        }])
    );
    let history = execute_tool(context(), "forensics.get_report_history", &json!({})).unwrap();
    assert!(history.as_array().unwrap().is_empty());
}

#[test]
fn timeline_search_and_empty_case_analysis_use_real_read_only_services() {
    let temporary = workspace();
    let case = case_service::create_case(temporary.path(), "MCP Read Models", None).unwrap();
    let conn = case.write_session().unwrap();
    let context = || {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            conn.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap()
    };

    let timeline = execute_tool(
        context(),
        "forensics.get_timeline_events",
        &json!({"limit":25}),
    )
    .unwrap();
    let timeline: transport::proto::meow::timeline::v1::TimelinePage =
        transport::proto_json::from_value("meow.timeline.v1.TimelinePage", timeline).unwrap();
    assert_eq!(timeline.total, 0);
    assert!(timeline.items.is_empty());
    let facets = execute_tool(
        context(),
        "forensics.get_timeline_facets",
        &json!({"bucketCount":20}),
    )
    .unwrap();
    let facets: transport::proto::meow::timeline::facets::v1::TimelineFacets =
        transport::proto_json::from_value("meow.timeline.facets.v1.TimelineFacets", facets)
            .unwrap();
    assert_eq!(facets.total_events, 0);
    assert!(facets.histogram.is_empty());
    let search = execute_tool(
        context(),
        "forensics.search_files",
        &json!({"query":"","entryType":"SEARCH_ENTRY_TYPE_FILE","dataSourceIds":[]}),
    )
    .unwrap();
    assert!(search.get("total").is_none());
    assert_eq!(search["coverage"]["complete"], true);

    let runtime = AnalysisSourceReadRuntime::default();
    let analysis_context = || McpHostAnalysisQueryContext {
        query: context(),
        runtime: &runtime,
    };
    assert!(execute_analysis_tool(
        analysis_context(),
        "forensics.get_case_overview",
        &json!({})
    )
    .is_ok());
    assert!(execute_analysis_tool(
        analysis_context(),
        "forensics.get_correlation_snapshot",
        &json!({})
    )
    .is_ok());
    let correlation = execute_analysis_tool(
        analysis_context(),
        "forensics.get_correlation_snapshot",
        &json!({"offset":0,"limit":25}),
    )
    .unwrap();
    let correlation: transport::proto::meow::correlation::v1::CorrelationSnapshotPage =
        transport::proto_json::from_value(
            "meow.correlation.v1.CorrelationSnapshotPage",
            correlation,
        )
        .unwrap();
    assert_eq!(correlation.offset, 0);
    assert_eq!(correlation.limit, 25);
    assert!(!correlation.has_more);
    assert!(matches!(
        execute_analysis_tool(
            analysis_context(),
            "forensics.get_correlation_snapshot",
            &json!({"limit":101})
        ),
        Err(McpHostServiceError::Invalid(_))
    ));
    let graph = execute_analysis_tool(
        analysis_context(),
        "forensics.query_graph",
        &json!({"startIds":[]}),
    )
    .unwrap();
    let graph: transport::proto::meow::graph::v1::GraphQueryResult =
        transport::proto_json::from_value("meow.graph.v1.GraphQueryResult", graph).unwrap();
    assert!(graph.nodes.is_empty());
    assert_eq!(graph.projection_status, "missing");
    for (name, arguments) in [
        (
            "forensics.get_correlation_snapshot",
            json!({"offset":u64::MAX.to_string(),"limit":1}),
        ),
        (
            "forensics.get_correlation_snapshot",
            json!({"offset":"0","limit":50,"sql":"select 1"}),
        ),
        ("forensics.query_graph", json!({"startIds":[],"limit":0})),
        (
            "forensics.query_graph",
            json!({"startIds":[],"hostPath":"source.db"}),
        ),
        (
            "forensics.get_provenance_chain",
            json!({"edgeId":"edge","caseId":"another-case"}),
        ),
    ] {
        assert!(
            matches!(
                execute_analysis_tool(analysis_context(), name, &arguments),
                Err(McpHostServiceError::Invalid(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn source_analysis_routes_share_validation_without_accepting_host_paths() {
    let temporary = workspace();
    let case = case_service::create_case(temporary.path(), "MCP Analysis Routes", None).unwrap();
    let conn = case.write_session().unwrap();
    let runtime = AnalysisSourceReadRuntime::default();
    let context = || McpHostAnalysisQueryContext {
        query: McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            conn.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap(),
        runtime: &runtime,
    };
    let source_tools = [
        "forensics.get_analysis_system_info",
        "forensics.get_evidence_classification_summary",
        "forensics.get_file_classification_board",
        "forensics.get_registry_summary",
        "forensics.get_registry_structured_summary",
        "forensics.get_browser_history_summary",
        "forensics.get_email_summary",
        "forensics.get_event_log_events",
        "forensics.get_linux_artifact_summary",
        "forensics.list_linux_services",
        "forensics.list_docker_containers",
        "forensics.list_docker_images",
        "forensics.get_android_device_info",
        "forensics.get_android_package_summary",
    ];
    for name in source_tools {
        let result =
            execute_analysis_tool(context(), name, &json!({"dataSourceId":"outside-case"}));
        let error = result.unwrap_err();
        assert!(error.to_string().contains("outside-case"), "{name}");
    }
    let report = mcp_adapter::read_analysis_report(&context().query, "outside-case", Vec::new())
        .unwrap_err();
    assert!(report.to_string().contains("outside-case"));
    let invalid = execute_analysis_tool(
        context(),
        "forensics.get_analysis_system_info",
        &json!({"dataSourceId":"outside-case","hostPath":"C:\\private"}),
    );
    assert!(matches!(invalid, Err(McpHostServiceError::Invalid(_))));
}

#[test]
fn mcp_timeline_schema_declares_protobuf_uint64_and_reference_fields() {
    let tool = tool_catalog()
        .into_iter()
        .find(|tool| tool.name == "forensics.get_timeline_events")
        .unwrap();
    let offset = tool.input_schema["properties"]["offset"]["$ref"]
        .as_str()
        .unwrap()
        .strip_prefix("#/$defs/")
        .unwrap();
    assert_eq!(tool.input_schema["$defs"][offset]["type"], "string");
    assert!(tool.description.contains("nextCursor"));
    let event = tool_catalog()
        .into_iter()
        .find(|tool| tool.name == "forensics.get_timeline_event")
        .unwrap();
    assert_eq!(
        event.input_schema["required"],
        serde_json::json!(["eventRef"])
    );
    assert!(event.input_schema["properties"].get("eventId").is_none());
}

#[test]
fn mcp_registry_deleted_hive_error_contract_preserves_metadata() {
    use analysis_core::registry_browser_service::RegistryBrowserError;
    use domain::error::{ErrorCategory, ServiceErrorCategory};

    let error = McpHostServiceError::Registry(RegistryBrowserError::DeletedHive);
    assert!(matches!(error.category(), ErrorCategory::Unsupported));
    assert_eq!(error.code(), Some("deletedHive"));
    assert_eq!(
        error.user_message(),
        Some("The selected registry hive is deleted.")
    );
    assert_eq!(error.recoverable(), Some(false));
    let response = transport::CommandError::from_typed_service_error(error);
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["code"], "deletedHive");
    assert_eq!(response["category"], "unsupported");
    assert_eq!(
        response["message"],
        "The selected registry hive is deleted."
    );
    assert_eq!(response["recoverable"], false);
}

#[test]
fn case_contexts_reject_mismatched_roots_and_identities() {
    let temp = tempfile::tempdir().unwrap();
    let first = app_services::cases::create_case(temp.path(), "First", None).unwrap();
    let second = app_services::cases::create_case(temp.path(), "Second", None).unwrap();
    let mut connection = first.write_session().unwrap();
    let operations = &app_services::cases::CaseOperations;

    assert!(
        McpHostQueryContext::new(operations, connection.read(), &first.case_root, &first.meta,)
            .is_ok()
    );
    assert!(matches!(
        McpHostQueryContext::new(
            operations,
            connection.read(),
            &second.case_root,
            &first.meta
        ),
        Err(case_operations::CaseBindingError::Mismatch)
    ));
    assert!(matches!(
        McpHostQueryContext::new(
            operations,
            connection.read(),
            &first.case_root,
            &second.meta
        ),
        Err(case_operations::CaseBindingError::Mismatch)
    ));
    assert!(matches!(
        case_operations::FileWriteCase::new(&*connection, &second.case_root, &first.meta.id),
        Err(case_operations::CaseBindingError::Mismatch)
    ));
    assert!(matches!(
        case_operations::TaskSubmission::new(
            &mut connection,
            &first.case_root,
            &second.meta.id,
            &second.session_id,
            "test",
            None,
        ),
        Err(case_operations::CaseBindingError::Mismatch)
    ));
}
