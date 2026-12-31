use std::path::Path;

use artifacts_browser::test_support::{chromium_history_bytes, HistoryUrl, HistoryVisit};

pub fn write_history(path: &Path, urls: &[String], title: &str, first_visit: i64) {
    let mut entries = Vec::with_capacity(urls.len());
    let mut visits = Vec::with_capacity(urls.len());
    for (index, url) in urls.iter().enumerate() {
        let id = i64::try_from(index).unwrap() + 1;
        let raw_time = Some(first_visit + id - 1);
        entries.push(HistoryUrl {
            id,
            url: Some(url),
            title: Some(title),
            visit_count: 1,
            raw_time,
        });
        visits.push(HistoryVisit {
            id,
            url_id: id,
            raw_time,
        });
    }
    std::fs::write(
        path,
        chromium_history_bytes(&entries, &visits, &[]).unwrap(),
    )
    .unwrap();
}
