//! Non-sensitive Kubernetes node and certificate identity extraction.
//!
//! Private keys (`.key`) and raw PEM payloads are never retained.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

use super::{KubernetesArtifactKind, KubernetesParserError, Result};

const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const NODE_CN_PREFIX: &str = "system:node:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KubeletFlagsSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname_override: Option<String>,
    pub cluster_dns: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kubeconfig_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject_common_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_name: Option<String>,
    pub sha256_fingerprint: String,
    pub is_ca_hint: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundle_ca_fingerprints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IdentityArtifactClue {
    KubeletFlags(KubeletFlagsSummary),
    Certificate(CertificateSummary),
}

#[derive(Debug, Default)]
pub struct NodeIdentityInputs<'a> {
    pub kubelet_hostname_overrides: &'a [String],
    pub client_certificate_nodes: &'a [String],
    pub kubeconfig_user_nodes: &'a [String],
    pub etcd_node_names: &'a [String],
    pub audit_node_names: &'a [String],
}

pub fn is_identity_clue_candidate(kind: KubernetesArtifactKind, path: &str) -> bool {
    match kind {
        KubernetesArtifactKind::KubeletConfig => true,
        KubernetesArtifactKind::Certificate => is_public_certificate_path(path),
        _ => false,
    }
}

pub fn is_public_certificate_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    (lower.ends_with(".crt") || lower.ends_with(".pem")) && !lower.ends_with(".key")
}

pub fn parse_identity_artifact(
    kind: KubernetesArtifactKind,
    path: &str,
    bytes: &[u8],
) -> Result<Option<IdentityArtifactClue>> {
    match kind {
        KubernetesArtifactKind::KubeletConfig => {
            let text =
                std::str::from_utf8(bytes).map_err(|_| KubernetesParserError::InvalidText)?;
            let summary = parse_kubelet_flags(text);
            if summary.hostname_override.is_none()
                && summary.cluster_dns.is_empty()
                && summary.kubeconfig_path.is_none()
            {
                Ok(None)
            } else {
                Ok(Some(IdentityArtifactClue::KubeletFlags(summary)))
            }
        }
        KubernetesArtifactKind::Certificate if is_public_certificate_path(path) => {
            let text = match std::str::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => return Ok(None),
            };
            Ok(parse_certificate_metadata(text).map(IdentityArtifactClue::Certificate))
        }
        _ => Ok(None),
    }
}

pub fn parse_kubelet_flags(input: &str) -> KubeletFlagsSummary {
    let mut hostname_override = None;
    let mut cluster_dns = BTreeSet::new();
    let mut kubeconfig_path = None;
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let tokens = tokenize_flag_line(line);
        let mut iter = tokens.iter();
        while let Some(token) = iter.next() {
            if let Some(value) = take_flag_value(token, &mut iter, "--hostname-override") {
                if hostname_override.is_none() && valid_identity_token(&value) {
                    hostname_override = Some(value);
                }
            } else if let Some(value) = take_flag_value(token, &mut iter, "--cluster-dns") {
                for entry in value.split(',') {
                    let trimmed = entry.trim();
                    if !trimmed.is_empty() {
                        cluster_dns.insert(trimmed.to_string());
                    }
                }
            } else if let Some(value) = take_flag_value(token, &mut iter, "--kubeconfig") {
                if kubeconfig_path.is_none() && !value.trim().is_empty() {
                    kubeconfig_path = Some(value);
                }
            }
        }
    }
    KubeletFlagsSummary {
        hostname_override,
        cluster_dns: cluster_dns.into_iter().collect(),
        kubeconfig_path,
    }
}

fn tokenize_flag_line(line: &str) -> Vec<String> {
    let body = line
        .split_once('=')
        .filter(|(key, _)| !key.trim().starts_with("--"))
        .map_or(line, |(_, rhs)| {
            let trimmed = rhs.trim();
            trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| {
                    trimmed
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                })
                .unwrap_or(trimmed)
        });
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in body.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => quote = Some(ch),
            (None, c) if c.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            (None, c) => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn take_flag_value<'a>(
    token: &'a str,
    iter: &mut std::slice::Iter<'a, String>,
    flag: &str,
) -> Option<String> {
    let prefix = format!("{flag}=");
    if let Some(rest) = token.strip_prefix(&prefix) {
        let trimmed = rest.trim().trim_matches('"').trim_matches('\'');
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if token == flag {
        let next = iter.next()?;
        let trimmed = next.trim().trim_matches('"').trim_matches('\'');
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNodeIdentity {
    pub node_name: Option<String>,
    pub source: Option<&'static str>,
    pub diagnostics: Vec<String>,
}

const MAX_PEM_BUNDLE_CERTS: usize = 16;
const MAX_CONFLICT_DIAG_VALUES: usize = 8;

pub fn parse_certificate_bundle_metadata(pem: &str) -> Vec<CertificateSummary> {
    decode_pem_certificates(pem)
        .into_iter()
        .filter_map(|der| {
            let sha256_fingerprint = hex::encode(Sha256::digest(&der));
            let (subject_common_name, is_ca_hint) = parse_x509_subject_cn_and_ca(&der)?;
            let node_name = subject_common_name
                .as_deref()
                .and_then(|cn| cn.strip_prefix(NODE_CN_PREFIX))
                .filter(|name| valid_identity_token(name))
                .map(str::to_string);
            Some(CertificateSummary {
                subject_common_name,
                node_name,
                sha256_fingerprint,
                is_ca_hint,
                bundle_ca_fingerprints: Vec::new(),
            })
        })
        .collect()
}

pub fn parse_certificate_metadata(pem: &str) -> Option<CertificateSummary> {
    let mut certs = parse_certificate_bundle_metadata(pem);
    if certs.is_empty() {
        return None;
    }
    let ca_fingerprints = collect_ca_fingerprints(&certs);
    let chosen = certs
        .iter()
        .position(|cert| !cert.is_ca_hint && cert.node_name.is_some())
        .or_else(|| certs.iter().position(|cert| !cert.is_ca_hint))
        .unwrap_or(0);
    let mut selected = certs.swap_remove(chosen);
    selected.bundle_ca_fingerprints = ca_fingerprints;
    Some(selected)
}

pub fn parse_certificate_data_base64(encoded_pem_b64: &str) -> Option<CertificateSummary> {
    let pem = decode_pem_base64(encoded_pem_b64)?;
    parse_certificate_metadata(&pem)
}

pub fn parse_ca_certificate_data_base64(encoded_pem_b64: &str) -> Option<CertificateSummary> {
    let pem = decode_pem_base64(encoded_pem_b64)?;
    let mut certs = parse_certificate_bundle_metadata(&pem);
    if certs.is_empty() {
        return None;
    }
    let ca_fingerprints = collect_ca_fingerprints(&certs);
    let chosen = certs.iter().position(|cert| cert.is_ca_hint).unwrap_or(0);
    let mut selected = certs.swap_remove(chosen);
    selected.bundle_ca_fingerprints = ca_fingerprints;
    Some(selected)
}

fn decode_pem_base64(encoded_pem_b64: &str) -> Option<String> {
    let cleaned: String = encoded_pem_b64
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let pem_bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .ok()?;
    String::from_utf8(pem_bytes).ok()
}

fn collect_ca_fingerprints(certs: &[CertificateSummary]) -> Vec<String> {
    let set: BTreeSet<String> = certs
        .iter()
        .filter(|cert| cert.is_ca_hint)
        .map(|cert| cert.sha256_fingerprint.clone())
        .collect();
    set.into_iter().collect()
}

pub fn resolve_node_identity(inputs: &NodeIdentityInputs<'_>) -> ResolvedNodeIdentity {
    for (candidates, source) in [
        (inputs.kubelet_hostname_overrides, "kubelet_flag"),
        (inputs.client_certificate_nodes, "client_certificate"),
        (inputs.kubeconfig_user_nodes, "kubeconfig_user"),
        (inputs.etcd_node_names, "etcd_node_record"),
        (inputs.audit_node_names, "audit_node_record"),
    ] {
        let unique: BTreeSet<&str> = candidates
            .iter()
            .map(String::as_str)
            .filter(|value| valid_identity_token(value))
            .collect();
        match unique.len() {
            0 => continue,
            1 => {
                return ResolvedNodeIdentity {
                    node_name: unique.into_iter().next().map(str::to_string),
                    source: Some(source),
                    diagnostics: Vec::new(),
                };
            }
            _ => {
                let preview: Vec<&str> = unique
                    .iter()
                    .copied()
                    .take(MAX_CONFLICT_DIAG_VALUES)
                    .collect();
                let suffix = if unique.len() > MAX_CONFLICT_DIAG_VALUES {
                    ",..."
                } else {
                    ""
                };
                return ResolvedNodeIdentity {
                    node_name: None,
                    source: None,
                    diagnostics: vec![format!(
                        "node_identity_conflict:{source}:{}{suffix}",
                        preview.join(",")
                    )],
                };
            }
        }
    }
    ResolvedNodeIdentity {
        node_name: None,
        source: None,
        diagnostics: Vec::new(),
    }
}

pub fn resolve_node_name(
    inputs: &NodeIdentityInputs<'_>,
) -> (Option<String>, Option<&'static str>) {
    let resolved = resolve_node_identity(inputs);
    (resolved.node_name, resolved.source)
}

fn valid_identity_token(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 253
        && !trimmed.chars().any(char::is_control)
        && !trimmed.contains(char::is_whitespace)
}

fn decode_pem_certificates(pem: &str) -> Vec<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut certs = Vec::new();
    let mut cursor = pem;
    while certs.len() < MAX_PEM_BUNDLE_CERTS {
        let Some(begin_pos) = cursor.find(BEGIN) else {
            break;
        };
        let rest = &cursor[begin_pos + BEGIN.len()..];
        let Some(end_pos) = rest.find(END) else {
            break;
        };
        let b64: String = rest[..end_pos]
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(b64) {
            certs.push(der);
        }
        cursor = &rest[end_pos + END.len()..];
    }
    certs
}

fn parse_x509_subject_cn_and_ca(der: &[u8]) -> Option<(Option<String>, bool)> {
    let (cert_body, rest) = read_tlv(der, 0x30)?;
    if !rest.is_empty() {
        return None;
    }
    let (tbs, _) = read_tlv(cert_body, 0x30)?;
    let mut cursor = tbs;
    // Optional explicit [0] version tag
    if cursor.first() == Some(&0xa0) {
        let (_, next) = read_tlv(cursor, 0xa0)?;
        cursor = next;
    }
    // serialNumber, signature, issuer, validity
    for expected_tag in [0x02, 0x30, 0x30, 0x30] {
        let (_, next) = read_tlv(cursor, expected_tag)?;
        cursor = next;
    }
    // subject RDNSequence — strictly distinct from issuer
    let (subject, mut after_subject) = read_tlv(cursor, 0x30)?;
    let cn = extract_cn_from_name(subject);
    let mut is_ca = false;
    // Scan remaining fields for explicit [3] extensions containing BasicConstraints
    while !after_subject.is_empty() {
        let (tag, value, next) = read_any_tlv(after_subject)?;
        after_subject = next;
        if tag == 0xa3 {
            is_ca = detect_ca_basic_constraints(value);
            break;
        }
    }
    Some((cn, is_ca))
}

fn extract_cn_from_name(name_body: &[u8]) -> Option<String> {
    let mut rdns = name_body;
    while !rdns.is_empty() {
        let (rdn, next_rdns) = read_tlv(rdns, 0x31)?;
        rdns = next_rdns;
        let mut atvs = rdn;
        while !atvs.is_empty() {
            let (atv, next_atvs) = read_tlv(atvs, 0x30)?;
            atvs = next_atvs;
            let (oid, value_bytes) = read_tlv(atv, 0x06)?;
            if oid == OID_COMMON_NAME {
                let (tag, text_bytes, _) = read_any_tlv(value_bytes)?;
                if matches!(tag, 0x0c | 0x13 | 0x16 | 0x14) {
                    return std::str::from_utf8(text_bytes).ok().map(str::to_string);
                }
            }
        }
    }
    None
}

fn detect_ca_basic_constraints(ext_wrapper: &[u8]) -> bool {
    let Some((exts, _)) = read_tlv(ext_wrapper, 0x30) else {
        return false;
    };
    let mut cursor = exts;
    while !cursor.is_empty() {
        let Some((ext, next)) = read_tlv(cursor, 0x30) else {
            return false;
        };
        cursor = next;
        let Some((oid, mut rest)) = read_tlv(ext, 0x06) else {
            continue;
        };
        if oid != OID_BASIC_CONSTRAINTS {
            continue;
        }
        // Optional critical BOOLEAN
        if rest.first() == Some(&0x01) {
            let Some((_, after_bool)) = read_tlv(rest, 0x01) else {
                return false;
            };
            rest = after_bool;
        }
        let Some((octet, _)) = read_tlv(rest, 0x04) else {
            return false;
        };
        let Some((bc_seq, _)) = read_tlv(octet, 0x30) else {
            return false;
        };
        if bc_seq.first() == Some(&0x01) {
            if let Some((flag, _)) = read_tlv(bc_seq, 0x01) {
                return flag.len() == 1 && flag[0] != 0;
            }
        }
        return false;
    }
    false
}

fn read_tlv(bytes: &[u8], expected_tag: u8) -> Option<(&[u8], &[u8])> {
    let (tag, value, rest) = read_any_tlv(bytes)?;
    (tag == expected_tag).then_some((value, rest))
}

fn read_any_tlv(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, after_tag) = bytes.split_first()?;
    let (&len_byte, after_len) = after_tag.split_first()?;
    let (length, content) = if len_byte & 0x80 == 0 {
        (len_byte as usize, after_len)
    } else {
        let count = (len_byte & 0x7f) as usize;
        if count == 0 || count > 4 || after_len.len() < count {
            return None;
        }
        let mut length = 0usize;
        for &b in &after_len[..count] {
            length = length.checked_shl(8)?.checked_add(b as usize)?;
        }
        (length, &after_len[count..])
    };
    if content.len() < length {
        return None;
    }
    Some((tag, &content[..length], &content[length..]))
}
