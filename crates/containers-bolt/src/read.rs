use bbolt_rs::{Bolt, DbApi, TxApi};
use std::{fs::File, path::Path};

use crate::{walk::Walker, BoltError, BoltMetadata, BoltReadOptions, BoltReadReport};

pub fn read_bolt(path: &Path, options: &BoltReadOptions) -> Result<BoltReadReport, BoltError> {
    read_bolt_file(File::open(path)?, options)
}

pub fn read_bolt_file(file: File, options: &BoltReadOptions) -> Result<BoltReadReport, BoltError> {
    if options.max_entries == 0
        || options.max_output_bytes == 0
        || options.max_depth == 0
        || options.max_depth > 64
        || options.prefix.len() > options.max_depth
    {
        return Err(BoltError::InvalidOptions);
    }
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > options.max_file_bytes {
        return Err(BoltError::FileLimit);
    }
    let db = Bolt::open_ro_file(file)?;
    let tx = db.begin()?;
    let metadata = BoltMetadata {
        page_size: u32::try_from(db.info().page_size).map_err(|_| BoltError::InvalidOptions)?,
        txid: tx.id().0,
        metadata_checksum_verified: true,
    };
    let mut walker = Walker::new(options, metadata);
    if options.prefix.is_empty() {
        for (name, bucket) in tx.iter_buckets() {
            walker.record(&[], name, None, true)?;
            let mut path = vec![name.to_vec()];
            walker.bucket(bucket, &mut path)?;
        }
    } else {
        let Some(bucket) = tx.bucket(&options.prefix[0]) else {
            walker.report.missing_bucket = Some(0);
            return Ok(walker.report);
        };
        walker.prefix(bucket, &options.prefix, 1)?;
    }
    Ok(walker.report)
}
