use containers_bolt::{BoltReadOptions, BoltWorkerInput, BoltWorkerLimits};
use source_kernel::resources::MIB;

pub const CONTAINERD_METADATA_PATH_SUFFIX: &str = "/io.containerd.metadata.v1.bolt/meta.db";

pub fn is_containerd_metadata_path(normalized_path: &str) -> bool {
    normalized_path.ends_with(CONTAINERD_METADATA_PATH_SUFFIX)
}

#[derive(Debug, Clone, Copy)]
pub enum BoltReadMode {
    EtcdMetadata,
    ContainerdImages,
}

impl BoltReadMode {
    pub const fn max_file_bytes(self) -> u64 {
        match self {
            Self::ContainerdImages => 32 * MIB,
            Self::EtcdMetadata => 512 * MIB,
        }
    }
}

pub(super) fn request(mode: BoltReadMode, input_size: u64) -> BoltWorkerInput {
    let images = matches!(mode, BoltReadMode::ContainerdImages);
    BoltWorkerInput {
        request_id: uuid::Uuid::new_v4().to_string(),
        input_path: std::path::PathBuf::new(),
        input_size,
        input_sha256: [0; 32],
        options: BoltReadOptions {
            prefix: if images {
                vec![b"v1".to_vec(), b"moby".to_vec(), b"images".to_vec()]
            } else {
                Vec::new()
            },
            record_keys: if images {
                vec![b"digest".to_vec()]
            } else {
                Vec::new()
            },
            value_keys: if images {
                vec![b"digest".to_vec()]
            } else {
                Vec::new()
            },
            parent_depth: if images { Some(2) } else { None },
            bucket_parent_depth: if images { Some(0) } else { None },
            include_buckets: true,
            parent_suffix: if images {
                vec![b"target".to_vec()]
            } else {
                Vec::new()
            },
            max_file_bytes: mode.max_file_bytes(),
            max_entries: if images { 1_048_576 } else { 131_072 },
            max_depth: 32,
            max_output_bytes: (64 * MIB) as usize,
        },
        limits: BoltWorkerLimits {
            memory_limit_bytes: if images { 256 * MIB } else { 768 * MIB },
            max_runtime_millis: 30_000,
        },
    }
}
