use std::collections::BTreeSet;

use domain::investigation::{RelationObservation, StorageReference};
use serde_json::Value;

use crate::cluster_service::KubernetesAuditEvent;

#[derive(Default)]
pub(super) struct Resources {
    namespaces: BTreeSet<String>,
    objects: BTreeSet<Resource>,
    incomplete: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Resource {
    kind: String,
    uid: String,
    version: String,
    file: String,
    name: String,
    claim: Option<(String, String)>,
    timestamp: Option<i64>,
    storage: Option<StorageReference>,
}

impl Resources {
    pub fn mark_incomplete(&mut self) {
        self.incomplete = true;
    }

    pub fn observe(&mut self, file: &str, events: &[KubernetesAuditEvent]) {
        for event in events {
            if event.stage.as_deref() != Some("ResponseComplete")
                || !matches!(event.response_code, Some(200..=299))
            {
                continue;
            }
            let Some(object) = &event.resource_object else {
                continue;
            };
            let timestamp = event
                .stage_timestamp
                .as_deref()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.timestamp());
            if let Some(items) = object.get("items").and_then(Value::as_array) {
                for item in items {
                    self.add(file, item, timestamp);
                }
            } else {
                self.add(file, object, timestamp);
            }
        }
    }

    fn add(&mut self, file: &str, object: &Value, timestamp: Option<i64>) {
        let text = |field| object.pointer(field).and_then(Value::as_str);
        let (Some(kind), Some(uid), Some(name)) =
            (text("/kind"), text("/metadata/uid"), text("/metadata/name"))
        else {
            return;
        };
        let Ok(id) = uuid::Uuid::parse_str(uid) else {
            return;
        };
        if id.is_nil() || name.is_empty() || name.len() > 253 {
            return;
        }
        if kind == "Namespace" && name == "kube-system" {
            self.namespaces.insert(id.to_string());
        }
        if self.objects.len() >= 4096 {
            self.mark_incomplete();
            return;
        }
        self.objects.insert(Resource {
            kind: kind.into(),
            uid: id.to_string(),
            version: text("/metadata/resourceVersion").unwrap_or_default().into(),
            file: file.into(),
            name: name.into(),
            claim: claim_reference(object),
            timestamp,
            storage: volume(object),
        });
    }

    pub fn identity(&self) -> Option<&str> {
        if self.incomplete || self.namespaces.len() != 1 {
            return None;
        }
        self.namespaces.first().map(String::as_str)
    }

    pub fn relations(&self, scope: &str) -> Vec<RelationObservation> {
        let mut relations = Vec::new();
        for resource in &self.objects {
            let Resource {
                kind,
                uid,
                version,
                file,
                ..
            } = resource;
            let target = format!("{scope}:{kind}:{uid}");
            let label = format!("{kind} {}", resource.name);
            let observation = RelationObservation {
                source_id: scope.into(),
                target_id: target.clone(),
                role: "manages".into(),
                source_label: "Kubernetes".into(),
                target_label: label.clone(),
                confidence: if self.identity().is_some() {
                    "proven"
                } else {
                    "candidate"
                }
                .into(),
                file_id: Some(file.clone()),
                version: (!version.is_empty()).then(|| version.clone()),
                observed_at: resource.timestamp,
                storage: None,
            };
            if let Some((claim_uid, claim_name)) = &resource.claim {
                relations.push(RelationObservation {
                    source_id: format!("{scope}:PersistentVolumeClaim:{claim_uid}"),
                    source_label: claim_name.clone(),
                    role: "consumes_storage".into(),
                    ..observation.clone()
                });
            }
            if let Some(storage) = &resource.storage {
                relations.push(RelationObservation {
                    source_id: target,
                    target_id: format!("storage:{uid}:{version}"),
                    role: "consumes_storage".into(),
                    source_label: label,
                    target_label: resource.name.clone(),
                    storage: Some(storage.clone()),
                    ..observation.clone()
                });
            }
            relations.push(observation);
        }
        relations
    }
}

fn claim_reference(object: &Value) -> Option<(String, String)> {
    if object.get("kind")?.as_str()? != "PersistentVolume" {
        return None;
    }
    let claim = object.pointer("/spec/claimRef")?;
    let uid = uuid::Uuid::parse_str(claim.get("uid")?.as_str()?).ok()?;
    let name = claim.get("name")?.as_str()?;
    let namespace = claim.get("namespace")?.as_str()?;
    if uid.is_nil() || name.is_empty() || namespace.is_empty() {
        return None;
    }
    Some((uid.to_string(), format!("{namespace}/{name}")))
}

fn volume(object: &Value) -> Option<StorageReference> {
    if object.get("kind")?.as_str()? != "PersistentVolume" {
        return None;
    }
    let csi = object.pointer("/spec/csi")?;
    let attrs = csi.get("volumeAttributes")?;
    let id = uuid::Uuid::parse_str(attrs.get("clusterID")?.as_str()?).ok()?;
    if id.is_nil() {
        return None;
    }
    let fsid = id.to_string();
    match csi.get("driver")?.as_str()? {
        "cephfs.csi.ceph.com" => Some(StorageReference::CephFs {
            fsid,
            name: attrs.get("fsName")?.as_str()?.into(),
        }),
        "rbd.csi.ceph.com" if attrs.get("staticVolume")?.as_str()? == "true" => {
            Some(StorageReference::Rbd {
                fsid,
                pool: match attrs.get("poolID").and_then(Value::as_str) {
                    Some(pool) => Some(pool.parse().ok()?),
                    None => None,
                },
                image: csi.get("volumeHandle")?.as_str()?.into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster_service/topology_resources.rs"]
mod tests;
