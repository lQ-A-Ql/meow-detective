//! Family coverage shared by full graphs and source-at-a-time case overviews.

use super::{
    artifact_family, confidence_rank, dedup_vec, has_family, CorrelationRuleGroup,
    CorrelationSourceGroup, CORRELATION_RULE_FAMILIES, LINUX_RULE_FAMILIES,
};
use domain::analysis_query::{
    CorrelationCluster, CorrelationConfidence, CorrelationLead, CorrelationProvenance,
};
use domain::analysis_query::{CorrelationCoverageStatusDto, CorrelationFamilyCoverageDto};
use std::cmp::Reverse;

pub(crate) fn build_family_coverage(
    leads: &[CorrelationLead],
    clusters: &[CorrelationCluster],
) -> Vec<CorrelationFamilyCoverageDto> {
    let mut coverage = Coverage::default();
    coverage.add(leads, clusters);
    coverage.finish()
}

pub(super) fn lead_order(lead: &CorrelationLead) -> (Reverse<u8>, Reverse<usize>, &str) {
    (
        Reverse(confidence_rank(&lead.confidence)),
        Reverse(lead.supporting_node_ids.len()),
        &lead.title,
    )
}

struct Sample {
    confidence: Reverse<u8>,
    support: Reverse<usize>,
    title: String,
    signal: String,
}

struct Family {
    name: &'static str,
    display: &'static str,
    observed: bool,
    leads: u32,
    high: u32,
    review: u32,
    clusters: u32,
    preferred: bool,
    samples: Vec<Sample>,
}

pub(super) struct Coverage(Vec<Family>);

impl Default for Coverage {
    fn default() -> Self {
        Self(
            CORRELATION_RULE_FAMILIES
                .into_iter()
                .chain(LINUX_RULE_FAMILIES)
                .enumerate()
                .map(|(index, (name, display))| Family {
                    name,
                    display,
                    observed: index < CORRELATION_RULE_FAMILIES.len(),
                    leads: 0,
                    high: 0,
                    review: 0,
                    clusters: 0,
                    preferred: false,
                    samples: Vec::new(),
                })
                .collect(),
        )
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LeadCoverageItem {
    #[serde(default)]
    pub families: Vec<String>,
    #[serde(default)]
    pub provenance: Vec<CorrelationProvenance>,
    #[serde(default)]
    pub match_signals: Vec<String>,
    pub confidence: CorrelationConfidence,
    #[serde(default)]
    pub supporting_node_ids: Vec<serde::de::IgnoredAny>,
    pub title: String,
    #[serde(default)]
    pub caveats: Vec<serde::de::IgnoredAny>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClusterCoverageItem {
    #[serde(default)]
    pub families: Vec<String>,
    #[serde(default)]
    pub provenance: Vec<CorrelationProvenance>,
    pub summary: String,
}

impl Coverage {
    pub(super) fn add(&mut self, leads: &[CorrelationLead], clusters: &[CorrelationCluster]) {
        for family in &mut self.0 {
            for lead in leads {
                if family.related(&lead.families, &lead.provenance)
                    || lead
                        .match_signals
                        .iter()
                        .any(|signal| family.matches(signal))
                {
                    family.add_lead_fields(
                        &lead.confidence,
                        lead.supporting_node_ids.len(),
                        &lead.title,
                        !lead.caveats.is_empty(),
                        &lead.match_signals,
                    );
                }
            }
            for cluster in clusters {
                if family.related(&cluster.families, &cluster.provenance)
                    || family.matches(&cluster.summary)
                {
                    family.clusters += 1;
                }
            }
        }
    }

    pub(super) fn add_overview_items(
        &mut self,
        leads: &[LeadCoverageItem],
        clusters: &[ClusterCoverageItem],
    ) {
        for family in &mut self.0 {
            for lead in leads {
                if family.related(&lead.families, &lead.provenance)
                    || lead
                        .match_signals
                        .iter()
                        .any(|signal| family.matches(signal))
                {
                    family.add_lead_fields(
                        &lead.confidence,
                        lead.supporting_node_ids.len(),
                        &lead.title,
                        !lead.caveats.is_empty(),
                        &lead.match_signals,
                    );
                }
            }
            for cluster in clusters {
                if family.related(&cluster.families, &cluster.provenance)
                    || family.matches(&cluster.summary)
                {
                    family.clusters += 1;
                }
            }
        }
    }

    pub(super) fn finish(self) -> Vec<CorrelationFamilyCoverageDto> {
        self.0
            .into_iter()
            .filter(|family| family.observed)
            .map(|family| CorrelationFamilyCoverageDto {
                family: family.name.to_owned(),
                display_name: family.display.to_owned(),
                status: family_coverage_status(family.leads, family.high),
                lead_count: family.leads,
                high_confidence_lead_count: family.high,
                review_lead_count: family.review,
                cluster_count: family.clusters,
                sample_signals: family
                    .samples
                    .into_iter()
                    .map(|sample| sample.signal)
                    .collect(),
            })
            .collect()
    }
}

impl Family {
    fn matches(&self, text: &str) -> bool {
        text.as_bytes()
            .windows(self.name.len())
            .any(|part| part.eq_ignore_ascii_case(self.name.as_bytes()))
    }

    fn related(&mut self, declared: &[String], provenance: &[CorrelationProvenance]) -> bool {
        if has_family(declared, self.name) {
            self.observed = true;
            return true;
        }
        provenance.iter().any(|item| {
            item.source_label.eq_ignore_ascii_case(self.name)
                || item.source_kind.eq_ignore_ascii_case(self.name)
                || item
                    .producer
                    .as_deref()
                    .is_some_and(|producer| self.matches(producer))
        })
    }

    fn add_lead_fields(
        &mut self,
        confidence: &CorrelationConfidence,
        support: usize,
        title: &str,
        has_caveats: bool,
        match_signals: &[String],
    ) {
        self.leads += 1;
        let high = matches!(
            confidence,
            CorrelationConfidence::Direct | CorrelationConfidence::Strong
        );
        self.high += u32::from(high);
        self.review += u32::from(!high || has_caveats);
        let order = (
            Reverse(confidence_rank(confidence)),
            Reverse(support),
            title,
        );
        for signal in match_signals {
            if self.matches(signal) {
                if !self.preferred {
                    self.samples.clear();
                    self.preferred = true;
                }
            } else if self.preferred {
                continue;
            }
            // Insert after ties to preserve the stable case-wide lead and signal order.
            let at = self
                .samples
                .partition_point(|s| (s.confidence, s.support, s.title.as_str()) <= order);
            if at < 3 {
                self.samples.insert(
                    at,
                    Sample {
                        confidence: order.0,
                        support: order.1,
                        title: order.2.to_owned(),
                        signal: signal.clone(),
                    },
                );
                self.samples.truncate(3);
            }
        }
    }
}

fn family_coverage_status(
    lead_count: u32,
    high_confidence_lead_count: u32,
) -> CorrelationCoverageStatusDto {
    if lead_count == 0 {
        CorrelationCoverageStatusDto::Missing
    } else if high_confidence_lead_count > 0 {
        CorrelationCoverageStatusDto::Covered
    } else {
        CorrelationCoverageStatusDto::Review
    }
}

pub(crate) fn derive_source_group_families(group: &CorrelationSourceGroup) -> Vec<String> {
    let mut families = group
        .artifacts
        .iter()
        .filter_map(artifact_family)
        .collect::<Vec<_>>();
    dedup_vec(&mut families);
    families
}

pub(crate) fn derive_rule_group_families(group: &CorrelationRuleGroup) -> Vec<String> {
    let mut families = group
        .matches
        .iter()
        .filter_map(|item| artifact_family(&item.artifact))
        .collect::<Vec<_>>();
    dedup_vec(&mut families);
    families
}
