# Meow storage integration

Upstream base: Fjall 3.1.13.

`OptimisticTxDatabase::batch` uses the native atomic batch commit path and
registers the written keys with the existing optimistic transaction oracle.
Batch construction runs independently on caller threads. Journal commit and
conflict-history publication share the transaction commit serialization point.
The batch owns its database handle and has no read set.

Meow uses this API for independently prepared artifact, timeline and lineage
records. Read-dependent mutations retain `write_tx`. The storage integration
tests under `crates/persistence-fjall/tests/` cover concurrent writers, retained
snapshots, atomic receipts and a transaction range read conflicting with a
native batch insert.

The oracle also removes expired transaction history through its ordered prefix;
active older snapshots continue to retain the conflict information they need.

`JOURNAL_BUFFER_BYTES` is raised from 8 KiB to 1 MiB and used in both
`Writer::from_file` and `Writer::create_new` to reduce journal flush syscalls.
`OptimisticTxDatabase::batch_with_capacity` preallocates the underlying write
batch, and `ConflictManager::mark_conflicts` inserts a batch's conflict keys
under a single mutex acquisition.

`Writer::create_new` and the creation branch of `Writer::from_file` drop the
file handle and remove the newly created journal file if preallocation or
fsync fails (for example under `StorageFull`). `Database::create_new` likewise
drops handles and removes newly created `0.jnl` / version marker files if
creating, writing, or syncing the version marker fails, preventing subsequent
opens from failing permanently with `AlreadyExists`.
