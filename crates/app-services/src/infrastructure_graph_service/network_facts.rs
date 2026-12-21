use std::net::IpAddr;

use domain::{CaseId, DataSourceId, FileEntry};
use persistence_source::repositories::InfrastructureNetworkConfigRow as ConfigRow;
use persistence_source::repositories::InfrastructureNetworkFactRepo as SourceNetworkFactRepo;
use persistence_sqlite::repositories::InfrastructureNetworkFactRecord as Fact;
use persistence_sqlite::repositories::InfrastructureNetworkFactRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteTx;
use persistence_sqlite::DbResult;
use sha2::{Digest, Sha256};

use super::network_input::{is_cni_candidate, NetworkFile, NetworkInput};
use source_reconstruction::cluster_service::parse_cni_config;

const MAX_NETWORK_CONFIG_ROWS: usize = 8_192;
const PARSER_ID: &str = "linux.network.config.v1";
const CNI_PARSER_ID: &str = "kubernetes.network.cni.v1";
const MAX_CNI_BYTES: u32 = 512 * 1024;

pub(crate) fn prepare_network_facts(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> DbResult<PreparedNetworkFacts> {
    let collected = collect_network_facts(case_conn, case_root, case_id)?;
    let mut by_source = InfrastructureNetworkFactRepo::new(case_conn)
        .list_host_sources(&case_id.0)?
        .into_iter()
        .map(|(_, source)| (source, Vec::new()))
        .collect::<std::collections::BTreeMap<String, Vec<Fact>>>();
    for fact in collected.facts {
        by_source
            .entry(fact.data_source_id.clone())
            .or_default()
            .push(fact);
    }
    Ok(PreparedNetworkFacts {
        by_source,
        inputs: collected.inputs,
    })
}

pub(crate) struct PreparedNetworkFacts {
    by_source: std::collections::BTreeMap<String, Vec<Fact>>,
    inputs: std::collections::BTreeMap<String, source_kernel::source_runtime::SourceReadScope>,
}

impl PreparedNetworkFacts {
    pub(crate) fn publish(&self, transaction: &CaseWriteTx<'_>, case_id: &CaseId) -> DbResult<()> {
        for (source_id, facts) in &self.by_source {
            if let Some(scope) = self.inputs.get(source_id) {
                scope
                    .validate_full()
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            }
            InfrastructureNetworkFactRepo::new(transaction)
                .replace_for_source(&case_id.0, source_id, facts)?;
            if let Some(scope) = self.inputs.get(source_id) {
                scope
                    .validate_full()
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            }
        }
        Ok(())
    }
}

struct CollectedNetworkFacts {
    facts: Vec<Fact>,
    inputs: std::collections::BTreeMap<String, source_kernel::source_runtime::SourceReadScope>,
}

fn collect_network_facts(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> DbResult<CollectedNetworkFacts> {
    let mut all_facts = Vec::new();
    let mut diagnostics = Vec::new();
    let mut inputs = std::collections::BTreeMap::new();
    let repo = InfrastructureNetworkFactRepo::new(case_conn);
    for (host_id, source_id) in repo.list_host_sources(&case_id.0)? {
        let source = DataSourceId(source_id.clone());
        let mut input = NetworkInput::open(case_conn, case_root, case_id, &source)?;
        let mut rows = SourceNetworkFactRepo::list_source_config_rows(
            &input.connection,
            &input.generation,
            MAX_NETWORK_CONFIG_ROWS + 1,
        )?;
        if rows.len() > MAX_NETWORK_CONFIG_ROWS {
            diagnostics.push(format!(
                "network fact row limit reached for source {source_id}"
            ));
            continue;
        }
        rows.sort_by(|left, right| {
            left.source_path
                .cmp(&right.source_path)
                .then_with(|| left.line_number.cmp(&right.line_number))
                .then_with(|| left.artifact_id.cmp(&right.artifact_id))
        });
        let mut facts = extract_network_facts(&case_id.0, &source_id, &host_id, &rows);
        facts.extend(super::platform_facts::extract(
            case_id, &source, &host_id, &rows,
        ));
        let entries = input.candidate_files()?;
        extract_cni_facts(
            case_id,
            &source,
            &mut input,
            &host_id,
            &entries,
            &mut facts,
            &mut diagnostics,
        )?;
        let (kubernetes_facts, kubernetes_diagnostics) = super::kubernetes_network_facts::extract(
            case_id, &source, &mut input, &host_id, &entries,
        )?;
        facts.extend(kubernetes_facts);
        diagnostics.extend(kubernetes_diagnostics);
        input.validate()?;
        all_facts.extend(facts);
        inputs.insert(source_id, input.scope());
    }
    if !diagnostics.is_empty() {
        tracing::warn!(case_id = %case_id.0, count = diagnostics.len(), "Case network projection has unavailable inputs");
    }
    Ok(CollectedNetworkFacts {
        facts: all_facts,
        inputs,
    })
}

#[allow(clippy::too_many_arguments)]
fn extract_cni_facts(
    case_id: &CaseId,
    source: &DataSourceId,
    input: &mut NetworkInput,
    host_id: &str,
    entries: &[FileEntry],
    facts: &mut Vec<Fact>,
    diagnostics: &mut Vec<String>,
) -> DbResult<()> {
    let candidates = entries.iter().filter(|entry| is_cni_candidate(&entry.path));
    for entry in candidates.take(128) {
        extract_cni_entry(case_id, source, input, host_id, entry, facts, diagnostics)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn extract_cni_entry(
    case_id: &CaseId,
    source: &DataSourceId,
    input: &mut NetworkInput,
    host_id: &str,
    entry: &FileEntry,
    facts: &mut Vec<Fact>,
    diagnostics: &mut Vec<String>,
) -> DbResult<()> {
    let entry = input.file(entry)?;
    let bytes = input.read(&entry, MAX_CNI_BYTES)?;
    let Ok(summary) = parse_cni_config(&bytes) else {
        diagnostics.push(format!(
            "CNI evidence could not be parsed for {}",
            entry.path
        ));
        return Ok(());
    };
    append_cni_facts(facts, case_id, source, host_id, &entry, summary);
    Ok(())
}

fn append_cni_facts(
    facts: &mut Vec<Fact>,
    case_id: &CaseId,
    source: &DataSourceId,
    host_id: &str,
    entry: &NetworkFile<'_>,
    summary: source_reconstruction::cluster_service::CniNetworkSummary,
) {
    if let Some(name) = summary.name.as_deref() {
        push_cni_fact(facts, case_id, source, host_id, entry, "name", name);
    }
    if let Some(version) = summary.cni_version.as_deref() {
        push_cni_fact(
            facts,
            case_id,
            source,
            host_id,
            entry,
            "cni_version",
            version,
        );
    }
    for plugin in summary.plugin_types {
        push_cni_fact(facts, case_id, source, host_id, entry, "plugin", &plugin);
    }
    if let Some(ipam) = summary.ipam_type {
        push_cni_fact(facts, case_id, source, host_id, entry, "ipam", &ipam);
    }
    for subnet in summary.subnets {
        push_cni_fact(facts, case_id, source, host_id, entry, "subnet", &subnet);
    }
    for route in summary.routes {
        push_cni_fact(facts, case_id, source, host_id, entry, "route", &route);
    }
}

fn push_cni_fact(
    facts: &mut Vec<Fact>,
    case_id: &CaseId,
    source: &DataSourceId,
    host_id: &str,
    entry: &NetworkFile<'_>,
    subject: &str,
    value: &str,
) {
    let row = ConfigRow {
        artifact_id: entry.id.0.clone(),
        file_id: entry.id.0.clone(),
        evidence_ref: entry.evidence_ref.clone(),
        source_path: entry.path.clone(),
        line_number: 1,
        line: value.to_string(),
    };
    push_fact_with_parser(
        facts,
        &case_id.0,
        &source.0,
        host_id,
        &row,
        "cni_network",
        subject,
        value,
        CNI_PARSER_ID,
    );
}

fn extract_network_facts(
    case_id: &str,
    source_id: &str,
    host_id: &str,
    rows: &[ConfigRow],
) -> Vec<Fact> {
    let mut facts = Vec::new();
    let mut offset = 0;
    while offset < rows.len() {
        let path = rows[offset].source_path.as_str();
        let end = rows[offset..]
            .iter()
            .position(|row| row.source_path != path)
            .map_or(rows.len(), |position| offset + position);
        let group = &rows[offset..end];
        let normalized = path.replace('\\', "/").to_ascii_lowercase();
        if normalized.ends_with("/etc/hosts") {
            parse_hosts(case_id, source_id, host_id, group, &mut facts);
        } else if normalized.ends_with("/etc/resolv.conf") {
            parse_resolver(case_id, source_id, host_id, group, &mut facts);
        } else if normalized.ends_with("/etc/network/interfaces") {
            parse_interfaces(case_id, source_id, host_id, group, &mut facts);
        } else if normalized.ends_with("/etc/pve/corosync.conf")
            || normalized.ends_with("/etc/corosync/corosync.conf")
        {
            parse_corosync(case_id, source_id, host_id, group, &mut facts);
        }
        offset = end;
    }
    facts
}

fn parse_hosts(
    case_id: &str,
    source_id: &str,
    host_id: &str,
    rows: &[ConfigRow],
    facts: &mut Vec<Fact>,
) {
    for row in rows {
        let parts = row.line.split_whitespace().collect::<Vec<_>>();
        if parts.len() < 2 || parts[0].parse::<IpAddr>().is_err() {
            continue;
        }
        for hostname in &parts[1..] {
            push_fact(
                facts,
                case_id,
                source_id,
                host_id,
                row,
                "hostname_mapping",
                hostname,
                parts[0],
            );
        }
    }
}

fn parse_resolver(
    case_id: &str,
    source_id: &str,
    host_id: &str,
    rows: &[ConfigRow],
    facts: &mut Vec<Fact>,
) {
    for row in rows {
        let parts = row.line.split_whitespace().collect::<Vec<_>>();
        if parts.len() == 2 && parts[0] == "nameserver" && parts[1].parse::<IpAddr>().is_ok() {
            push_fact(
                facts,
                case_id,
                source_id,
                host_id,
                row,
                "dns_server",
                "resolver",
                parts[1],
            );
        }
    }
}

fn parse_interfaces(
    case_id: &str,
    source_id: &str,
    host_id: &str,
    rows: &[ConfigRow],
    facts: &mut Vec<Fact>,
) {
    let mut interface = String::new();
    for row in rows {
        let parts = row.line.split_whitespace().collect::<Vec<_>>();
        if parts.len() >= 2 && parts[0] == "iface" {
            interface = parts[1].to_string();
            continue;
        }
        if interface.is_empty() || parts.len() < 2 {
            continue;
        }
        match parts[0] {
            "address" if valid_address(parts[1]) => push_fact(
                facts,
                case_id,
                source_id,
                host_id,
                row,
                "interface_address",
                &interface,
                parts[1],
            ),
            "gateway" if parts[1].parse::<IpAddr>().is_ok() => push_fact(
                facts, case_id, source_id, host_id, row, "gateway", &interface, parts[1],
            ),
            "bridge-ports" => {
                for port in &parts[1..] {
                    if *port != "none" {
                        push_fact(
                            facts,
                            case_id,
                            source_id,
                            host_id,
                            row,
                            "bridge_member",
                            &interface,
                            port,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

fn parse_corosync(
    case_id: &str,
    source_id: &str,
    host_id: &str,
    rows: &[ConfigRow],
    facts: &mut Vec<Fact>,
) {
    let mut node_name = String::new();
    let mut links: Vec<(&ConfigRow, String, String)> = Vec::new();
    let mut in_node = false;
    for row in rows {
        let line = row.line.trim();
        if line.starts_with("node {") {
            in_node = true;
            node_name.clear();
            links.clear();
        } else if in_node && line == "}" {
            for (link_row, link_kind, address) in links.drain(..) {
                push_fact(
                    facts,
                    case_id,
                    source_id,
                    host_id,
                    link_row,
                    "cluster_link",
                    &node_name,
                    &format!("{link_kind}:{address}"),
                );
            }
            in_node = false;
        } else if in_node {
            if let Some((key, value)) = line.split_once(':') {
                let key = key.trim();
                let value = value.trim();
                if key == "name" {
                    node_name = value.to_string();
                } else if key.starts_with("ring") && key.ends_with("_addr") && valid_address(value)
                {
                    links.push((row, key.to_string(), value.to_string()));
                }
            }
        }
    }
}

fn valid_address(value: &str) -> bool {
    if let Some((address, prefix)) = value.split_once('/') {
        return address.parse::<IpAddr>().ok().is_some_and(|ip| {
            prefix
                .parse::<u8>()
                .ok()
                .is_some_and(|bits| bits <= if ip.is_ipv4() { 32 } else { 128 })
        });
    }
    value.parse::<IpAddr>().is_ok()
}

#[allow(clippy::too_many_arguments)]
fn push_fact(
    facts: &mut Vec<Fact>,
    case_id: &str,
    source_id: &str,
    host_id: &str,
    row: &ConfigRow,
    kind: &str,
    subject: &str,
    value: &str,
) {
    push_fact_with_parser(
        facts, case_id, source_id, host_id, row, kind, subject, value, PARSER_ID,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_fact_with_parser(
    facts: &mut Vec<Fact>,
    case_id: &str,
    source_id: &str,
    host_id: &str,
    row: &ConfigRow,
    kind: &str,
    subject: &str,
    value: &str,
    parser: &str,
) {
    if subject.is_empty()
        || subject.len() > 256
        || value.is_empty()
        || value.len() > 1024
        || row.line_number == 0
    {
        return;
    }
    let identity = format!(
        "{case_id}\0{source_id}\0{}\0{}\0{kind}\0{subject}\0{value}",
        row.file_id, row.line_number
    );
    let id = format!(
        "network:{}",
        hex::encode(Sha256::digest(identity.as_bytes()))
    );
    facts.push(Fact {
        id,
        case_id: case_id.to_string(),
        data_source_id: source_id.to_string(),
        environment_object_id: host_id.to_string(),
        file_id: row.file_id.clone(),
        evidence_ref: row.evidence_ref.clone(),
        source_path: row.source_path.clone(),
        line_number: row.line_number,
        fact_kind: kind.to_string(),
        subject: subject.to_string(),
        value: value.to_string(),
        assertion_kind: "configured".to_string(),
        confidence: "candidate".to_string(),
        parser: parser.to_string(),
        source_artifact_id: row.artifact_id.clone(),
    });
}

#[cfg(test)]
#[path = "../../tests/unit/infrastructure_graph_service/network_facts.rs"]
mod tests;
