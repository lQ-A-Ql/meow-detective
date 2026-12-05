use super::*;

fn event(id: &str, source: &str, ts: &str, path: &str, text: &str) -> TimelineEventDto {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "sourceObjectId": source,
        "eventType": id,
        "ts": ts,
        "title": text,
        "description": "",
        "attrs": {"path": path}
    }))
    .unwrap()
}

#[test]
fn shared_timeline_context_preserves_time_boundaries_source_exclusion_and_matching() {
    let timelines = [
        event(
            "own",
            "target",
            "2026-12-05T12:00:00Z",
            "C:/Temp/file.exe",
            "",
        ),
        event(
            "path",
            "other",
            "2026-12-06T12:00:00Z",
            "c:\\temp\\FILE.EXE",
            "",
        ),
        event(
            "text",
            "other",
            "2026-12-04T12:00:00Z",
            "",
            "NEEDLE in title",
        ),
        event(
            "late",
            "other",
            "2026-12-06T12:00:01Z",
            "C:/Temp/file.exe",
            "",
        ),
        event("invalid", "other", "invalid", "C:/Temp/file.exe", ""),
        event(
            "unrelated",
            "other",
            "2026-12-05T12:00:00Z",
            "C:/other.exe",
            "",
        ),
    ];
    let context = TimelineContext::new(&timelines);
    assert_eq!(context.entries.len(), 5);
    let times = [parse_rfc3339_utc("2026-12-05T12:00:00Z").unwrap()];
    let paths = BTreeSet::from([path_suffix_key("C:/Temp/file.exe")]);
    let needles = BTreeSet::from(["needle".to_string()]);
    let signals = find_proximate_timelines(&context.entries, "target", &times, &paths, &needles);
    assert_eq!(
        signals,
        ["path @ 2026-12-06T12:00:00Z", "text @ 2026-12-04T12:00:00Z",]
    );
    let no_paths = BTreeSet::new();
    assert_eq!(
        find_proximate_timelines(&context.entries, "target", &times, &no_paths, &needles),
        ["text @ 2026-12-04T12:00:00Z"]
    );
}
