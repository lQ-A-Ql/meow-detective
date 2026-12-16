use std::{path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::{RadosReplicaSource, ReplicaIdentity};
use domain::{CaseId, DataSourceId};
use persistence_source::repositories::ceph_osd_repo::CephOsdRepo;
use persistence_sqlite::repositories::ceph_rbd_lineage_repo::CephRbdReplicaRecord;
use source_kernel::source_db;

use super::{ensure_not_cancelled, DerivedSourceError, DerivedSourceResult};

pub(super) fn load_cluster_replicas(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    parent_ids: &[DataSourceId],
    cancel_token: &AtomicBool,
) -> DerivedSourceResult<(Vec<RadosReplicaSource>, Vec<CephRbdReplicaRecord>)> {
    let mut replicas = Vec::with_capacity(parent_ids.len());
    let mut records = Vec::with_capacity(parent_ids.len());
    for source_id in parent_ids {
        ensure_not_cancelled(cancel_token)?;
        let source =
            source_db::open_reconstruction_source_by_id(case_conn, case_root, case_id, source_id)
                .map_err(|error| {
                DerivedSourceError::Database(persistence_sqlite::DbError::System(error.to_string()))
            })?;
        let source_db_path = persistence_source::control::registered_source_db_path(
            case_conn, case_root, source_id,
        )?;
        let inventories = CephOsdRepo::new(&source.connection).find_by_data_source(&source_id.0)?;
        let candidates = inventories
            .into_iter()
            .filter(|inventory| inventory.whoami.is_some())
            .collect::<Vec<_>>();
        let inventory = match candidates.as_slice() {
            [inventory] => inventory,
            [] => continue,
            _ => {
                return Err(DerivedSourceError::ConflictingInventory {
                    data_source_id: source_id.0.clone(),
                })
            }
        };
        let osd_id = inventory
            .whoami
            .ok_or_else(|| DerivedSourceError::MissingInventory {
                data_source_id: source_id.0.clone(),
            })?;
        replicas.push(
            RadosReplicaSource::with_identity(
                source_id.clone(),
                inventory.id.clone(),
                source_db_path,
                ReplicaIdentity::from_inventory(
                    inventory.whoami,
                    inventory.osd_uuid.clone(),
                    inventory.ceph_fsid.clone(),
                ),
            )
            .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?,
        );
        records.push(CephRbdReplicaRecord {
            ordinal: records.len() as u32,
            source_data_source_id: source_id.0.clone(),
            inventory_id: inventory.id.clone(),
            osd_id,
        });
    }
    Ok((replicas, records))
}
