use crate::correlation::coverage::Coverage;
use domain::analysis_query::{CorrelationConfidence, CorrelationLead};

fn lead(title: &str, confidence: CorrelationConfidence, signals: &[&str]) -> CorrelationLead {
    CorrelationLead {
        id: title.into(),
        title: title.into(),
        summary: String::new(),
        confidence,
        families: vec!["Prefetch".into()],
        primary_file_id: "file".into(),
        supporting_node_ids: vec!["node".into()],
        match_signals: signals.iter().map(|value| (*value).into()).collect(),
        jumps: vec![],
        provenance: vec![],
        caveats: vec![],
    }
}

#[test]
fn later_sources_can_displace_earlier_signals_and_declare_a_linux_family() {
    use CorrelationConfidence::{Direct, Strong, Weak};
    let mut coverage = Coverage::default();
    coverage.add(
        &[
            lead("A", Direct, &["generic", "LinuxWtmp login"]),
            lead("B", Weak, &["Prefetch weak"]),
            lead("C", Strong, &["Prefetch first", "Prefetch second"]),
        ],
        &[],
    );
    let mut direct = lead("D", Direct, &["PREFETCH direct"]);
    direct.families.push("LinuxWtmp".into());
    direct.caveats.push("review".into());
    coverage.add(&[direct, lead("C", Strong, &["Prefetch tied"])], &[]);
    let families = coverage.finish();
    let prefetch = families
        .iter()
        .find(|row| row.family == "Prefetch")
        .unwrap();
    assert_eq!(prefetch.lead_count, 5);
    assert_eq!(prefetch.high_confidence_lead_count, 4);
    assert_eq!(prefetch.review_lead_count, 2);
    assert_eq!(
        prefetch.sample_signals,
        ["PREFETCH direct", "Prefetch first", "Prefetch second"]
    );
    let linux = families
        .iter()
        .find(|row| row.family == "LinuxWtmp")
        .unwrap();
    assert_eq!(linux.lead_count, 2);
    assert_eq!(linux.sample_signals, ["LinuxWtmp login"]);
}
