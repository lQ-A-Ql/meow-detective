use crate::{
    bluestore_semantic::{
        collection::decode_collection,
        object_value::{decode_object, decode_object_value},
        shared_blob::decode_shared_blob,
        super_value::decode_super,
        types::{
            BlueStoreBlob, BlueStoreDecodedRecord, BlueStoreKeySpace, BlueStoreObjectKey,
            BlueStoreObjectRecord, BlueStoreSemanticLimits,
        },
    },
    error::{CephWireError, Result},
};

/// Decodes a latest-state BlueStore object value using an already-decoded
/// object key so callers do not decode the same logical key or onode twice.
pub fn decode_bluestore_object_value(
    key: BlueStoreObjectKey,
    logical_key_len: usize,
    value: &[u8],
    spanning_blobs: Option<&[BlueStoreBlob]>,
    limits: BlueStoreSemanticLimits,
) -> Result<BlueStoreObjectRecord> {
    validate_input_lengths(logical_key_len, value.len(), limits)?;
    decode_object_value(key, logical_key_len, value, spanning_blobs, limits)
}

/// Decodes a latest-state BlueStore default-column-family value.
///
/// `logical_key` must have the RocksDB column-family prefix (`S`, `C`, `O`, or
/// `X`) removed by the caller.
pub fn decode_bluestore_latest_value(
    key_space: BlueStoreKeySpace,
    logical_key: &[u8],
    value: &[u8],
    limits: BlueStoreSemanticLimits,
) -> Result<BlueStoreDecodedRecord> {
    decode_latest_value(key_space, logical_key, value, None, limits)
}

/// Decodes a latest-state BlueStore value with its owning onode's spanning
/// blob context. The context is used only for object extent-shard values.
pub fn decode_bluestore_latest_value_with_spanning_blobs(
    key_space: BlueStoreKeySpace,
    logical_key: &[u8],
    value: &[u8],
    spanning_blobs: &[BlueStoreBlob],
    limits: BlueStoreSemanticLimits,
) -> Result<BlueStoreDecodedRecord> {
    decode_latest_value(key_space, logical_key, value, Some(spanning_blobs), limits)
}

fn decode_latest_value(
    key_space: BlueStoreKeySpace,
    logical_key: &[u8],
    value: &[u8],
    spanning_blobs: Option<&[BlueStoreBlob]>,
    limits: BlueStoreSemanticLimits,
) -> Result<BlueStoreDecodedRecord> {
    validate_input_lengths(logical_key.len(), value.len(), limits)?;
    match key_space {
        BlueStoreKeySpace::Super => {
            decode_super(logical_key, value, limits).map(BlueStoreDecodedRecord::Super)
        }
        BlueStoreKeySpace::Collection => {
            decode_collection(logical_key, value, limits).map(BlueStoreDecodedRecord::Collection)
        }
        BlueStoreKeySpace::Object => decode_object(logical_key, value, spanning_blobs, limits)
            .map(Box::new)
            .map(BlueStoreDecodedRecord::Object),
        BlueStoreKeySpace::SharedBlob => {
            decode_shared_blob(logical_key, value, limits).map(BlueStoreDecodedRecord::SharedBlob)
        }
    }
}

fn validate_input_lengths(
    logical_key_len: usize,
    value_len: usize,
    limits: BlueStoreSemanticLimits,
) -> Result<()> {
    if logical_key_len > limits.max_logical_key_bytes {
        return Err(CephWireError::LengthLimit {
            context: "BlueStore logical key",
            length: logical_key_len,
            limit: limits.max_logical_key_bytes,
        });
    }
    if value_len > limits.max_value_bytes {
        return Err(CephWireError::LengthLimit {
            context: "BlueStore value",
            length: value_len,
            limit: limits.max_value_bytes,
        });
    }
    Ok(())
}
