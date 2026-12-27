use super::*;

#[test]
fn case_overview_contract_contains_only_overview_facts() {
    let value = serde_json::json!({
        "generatedAt": "2026-08-02T00:00:00Z",
        "dataSources": [],
        "timelineEventCount": 12,
        "artifactFamilyCounts": [{"family":"LinuxJournal", "count":7}],
        "correlationStatistics": {
            "nodeCount":3, "edgeCount":2, "clusterCount":1, "leadCount":1,
            "familyCoverage":[{
                "family":"LinuxJournal", "displayName":"Journal", "status":"covered",
                "leadCount":1, "highConfidenceLeadCount":1, "reviewLeadCount":0,
                "clusterCount":1, "sampleSignals":[]
            }]
        },
        "platformCoverage": {
            "windowsArtifactFamilies":0, "linuxArtifactFamilies":1,
            "crossPlatformArtifactFamilies":0, "unknownArtifactFamilies":0,
            "totalFamilies":1, "windowsFamilies":[], "linuxFamilies":["LinuxJournal"],
            "crossPlatformFamilies":[], "unknownFamilies":[]
        },
        "batchStatus": {
            "activeJobs":1,"completedJobs":2,"failedJobs":0,"queuedJobs":0,"totalJobs":3
        }
    });
    let overview: CaseOverviewSnapshotDto = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(overview.timeline_event_count, 12);
    assert_eq!(overview.artifact_family_counts[0].count, 7);
    assert_eq!(overview.correlation_statistics.lead_count, 1);
    assert_eq!(serde_json::to_value(overview).unwrap(), value);
}
