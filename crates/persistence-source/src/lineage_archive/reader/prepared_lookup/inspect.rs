use std::{collections::HashMap, sync::atomic::AtomicBool};

use domain::{
    evidence_lineage::{EvidenceRef, LineageRelationKind},
    structure::SourceRevisionRef,
};
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{
    ArchiveSeal, ArchivedOutputAssertion, ArchivedSubjectInspect,
};
use serde::Deserialize;

use super::super::super::history::cmp_encoded_id;
use super::super::fjall_body::read_archive_records;
use super::super::fjall_lookup::{query_archive_index, sorted_unique_by_encoded_id, HitPolicy};
use super::super::registration::budget;
use super::{Error, Index, PreparedIndex, ReadView, Registration, Result};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::lineage_archive::reader) struct InspectRecord {
    pub(in crate::lineage_archive::reader) version: InspectVersion,
    pub(in crate::lineage_archive::reader) relation: LineageRelationKind,
    pub(in crate::lineage_archive::reader) execution: InspectExecution,
    pub(in crate::lineage_archive::reader) first_publication: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::lineage_archive::reader) struct InspectVersion {
    pub(in crate::lineage_archive::reader) definition: InspectDefinition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::lineage_archive::reader) struct InspectDefinition {
    pub(in crate::lineage_archive::reader) subject: EvidenceRef,
    pub(in crate::lineage_archive::reader) fixed_inputs: Vec<EvidenceRef>,
}

#[derive(Deserialize)]
pub(in crate::lineage_archive::reader) struct InspectExecution {
    pub(in crate::lineage_archive::reader) subject: EvidenceRef,
    pub(in crate::lineage_archive::reader) verification: InspectVerification,
}

#[derive(Deserialize)]
pub(in crate::lineage_archive::reader) struct InspectVerification {
    pub(in crate::lineage_archive::reader) receipt: InspectReceipt,
}

#[derive(Deserialize)]
pub(in crate::lineage_archive::reader) struct InspectReceipt {
    pub(in crate::lineage_archive::reader) id: String,
}

pub(in crate::lineage_archive::reader) fn decode_inspect_record(
    seal: &ArchiveSeal,
    bytes: &[u8],
) -> Result<InspectRecord> {
    let raw: InspectRecord = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    Ok(raw)
}

impl InspectRecord {
    pub(in crate::lineage_archive::reader) fn matching_reference(
        &self,
        case: &str,
        id: &str,
    ) -> Result<EvidenceRef> {
        for reference in std::iter::once(&self.version.definition.subject)
            .chain(&self.version.definition.fixed_inputs)
            .chain(std::iter::once(&self.execution.subject))
        {
            if reference.case_id() == case && reference.canonical_id_str() == id {
                return Ok(reference.clone());
            }
        }
        Err(Error::Conflict("archive reference identity"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HitKind {
    Ref,
    Subject,
}

impl PreparedIndex {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn inspect_subjects(
        &self,
        store: &SourceStore,
        view_slot: &std::cell::RefCell<Option<ReadView>>,
        registrations: &[Registration],
        case: &str,
        source: &SourceRevisionRef,
        ids: &[String],
    ) -> Result<HashMap<String, ArchivedSubjectInspect>> {
        if case != source.case_id {
            return Err(Error::ArchiveHistoryChanged);
        }
        let mut out: HashMap<_, ArchivedSubjectInspect> = ids
            .iter()
            .map(|id| (id.clone(), ArchivedSubjectInspect::default()))
            .collect();
        if registrations.is_empty() || ids.is_empty() {
            return Ok(out);
        }
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let sorted = sorted_unique_by_encoded_id(&refs);
        let scoped: Vec<Registration> = registrations
            .iter()
            .filter(|entry| {
                entry.seal.source_id == source.source_id && entry.seal.revision == source.revision
            })
            .cloned()
            .collect();
        if scoped.is_empty() {
            return Ok(out);
        }
        let cancel = AtomicBool::new(false);
        let mut view_guard = view_slot.borrow_mut();
        let view = view_guard.get_or_insert_with(|| ReadView::new(store));
        if view.sequence_mismatch(store) {
            *view = ReadView::new(store);
        }
        let mut per_reg = self.collect_subject_hits(view, &scoped, &sorted, &cancel)?;
        let mut bytes_used = 0usize;
        for (reg_idx, hits) in per_reg.drain(..).enumerate() {
            if !hits.is_empty() {
                read_inspected_archive(
                    view,
                    &scoped[reg_idx],
                    case,
                    source,
                    &sorted,
                    hits,
                    &cancel,
                    &mut bytes_used,
                    &mut out,
                )?;
            }
        }
        Ok(out)
    }

    fn collect_subject_hits(
        &self,
        view: &ReadView,
        scoped: &[Registration],
        sorted: &[&str],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vec<(u64, HitKind, usize)>>> {
        let mut per_reg: Vec<Vec<(u64, HitKind, usize)>> = vec![Vec::new(); scoped.len()];
        for (reg_idx, hits) in self.reference_locations(view, scoped, sorted, cancel)? {
            for (ordinal, key_idx) in hits {
                per_reg[reg_idx].push((ordinal, HitKind::Ref, key_idx));
            }
        }
        for (reg_idx, reg) in scoped.iter().enumerate() {
            if reg.seal.kind != "native-processing" {
                continue;
            }
            let slot = self
                .verified_slot(&reg.seal)
                .ok_or(Error::ArchiveHistoryChanged)?;
            let wanted: Vec<&str> = sorted
                .iter()
                .copied()
                .filter(|id| {
                    slot.filter
                        .as_ref()
                        .is_none_or(|keys| !keys.excludes(Index::BySubject, id))
                })
                .collect();
            if wanted.is_empty() {
                continue;
            }
            query_archive_index(
                &view.snapshot,
                &reg.seal,
                Index::BySubject,
                &wanted,
                HitPolicy::AllOrdinals,
                cancel,
                |wanted_idx, ordinal| {
                    let key_idx = sorted
                        .binary_search_by(|k| cmp_encoded_id(k, wanted[wanted_idx]))
                        .expect("wanted key in sorted slice");
                    per_reg[reg_idx].push((ordinal, HitKind::Subject, key_idx));
                    Ok(())
                },
            )?;
        }
        Ok(per_reg)
    }
}

#[allow(clippy::too_many_arguments)]
fn read_inspected_archive(
    view: &mut ReadView,
    reg: &Registration,
    case: &str,
    source: &SourceRevisionRef,
    sorted: &[&str],
    mut hits: Vec<(u64, HitKind, usize)>,
    cancel: &AtomicBool,
    bytes_used: &mut usize,
    out: &mut HashMap<String, ArchivedSubjectInspect>,
) -> Result<()> {
    hits.sort_unstable();
    let mut ordinals = Vec::with_capacity(hits.len());
    for &(ord, _, _) in &hits {
        if ordinals.last() != Some(&ord) {
            ordinals.push(ord);
        }
    }
    let mut hit_pos = 0usize;
    read_archive_records(
        &view.snapshot,
        &reg.seal,
        &ordinals,
        &mut view.proof_nodes,
        cancel,
        |ordinal, raw| {
            let start = hit_pos;
            while hit_pos < hits.len() && hits[hit_pos].0 == ordinal {
                hit_pos += 1;
            }
            let group = &hits[start..hit_pos];
            if reg.seal.kind == "namespace" {
                for &(_, kind, key_idx) in group {
                    debug_assert!(kind == HitKind::Ref);
                    let id = sorted[key_idx];
                    let file =
                        super::references::extract_namespace_file(&reg.seal, source, raw, id)?;
                    let matched = file.into_evidence_ref()?;
                    budget::charge(bytes_used, budget::reference(&matched))?;
                    out.get_mut(id)
                        .expect("requested reference")
                        .matched_reference = Some(matched);
                }
                return Ok(());
            }
            apply_processing_record(reg, case, sorted, group, raw, bytes_used, out)
        },
    )?;
    Ok(())
}

fn apply_processing_record(
    reg: &Registration,
    case: &str,
    sorted: &[&str],
    group: &[(u64, HitKind, usize)],
    raw: &[u8],
    bytes_used: &mut usize,
    out: &mut HashMap<String, ArchivedSubjectInspect>,
) -> Result<()> {
    let decoded = decode_inspect_record(&reg.seal, raw)?;
    for &(_, kind, key_idx) in group {
        let id = sorted[key_idx];
        let entry = out.get_mut(id).expect("requested subject");
        match kind {
            HitKind::Ref => {
                let matched = decoded.matching_reference(case, id)?;
                budget::charge(bytes_used, budget::reference(&matched))?;
                entry.matched_reference = Some(matched);
            }
            HitKind::Subject => {
                let subject = &decoded.version.definition.subject;
                if subject.canonical_id_str() != id || subject.case_id() != case {
                    return Err(Error::Conflict("archive index identity"));
                }
                if decoded.relation.requires_input() && decoded.first_publication {
                    if entry.outputs.len() >= 4096 {
                        return Err(Error::Limit("availability references"));
                    }
                    let output = ArchivedOutputAssertion {
                        assertion: decoded.execution.subject.clone(),
                        subject: subject.clone(),
                        fixed_inputs: decoded.version.definition.fixed_inputs.clone(),
                        relation: decoded.relation,
                        ledger_sequence: reg.sequence,
                    };
                    budget::charge(bytes_used, budget::output(&output))?;
                    entry.outputs.push(output);
                }
            }
        }
    }
    Ok(())
}
