# Analysis Extraction Scheduling

Windows and Linux analysis use `analysis_core::analysis_service::run_bound_analysis`.
Platform analyzers select capabilities and input policies. Resource ownership and
publication belong to the shared runner.

## Source ownership and resources

An extraction owner is keyed by `(case_id, source_id)`. `run_bound_analysis`
acquires it before the extraction memory reservation and retains it through
completion. Windows and Linux extraction reserve 192 MiB for shared buffers.
Android metadata analysis reserves 96 MiB for shared buffers. Independent sources
can execute concurrently. Each source has its own SQLite connections, bound read
scope, staged Fjall generation and parser inputs. The source generation
compare-and-set and receipt publication continue to validate the selected input.

Checkpoint reuse requires the selected generation to match the artifact
generation recorded by the confirmed result. A later unconfirmed generation
must complete analysis and publication before its checkpoints become eligible.
Existing timeline records retain their independent producer ownership.

Worker count follows the available logical processors, the explicit request
limit, and the existing RSS policy with a 192 MiB estimate per worker.
The shared resource pool controls memory, readers, handles and operation CPU
permits. The same root ledger has a 1536 MiB Standard or 6144 MiB
Workstation estimate limit. New root grants are bounded both by the unused
estimate limit and by the sampled physical/RSS and system-commit headrooms.
Each host constraint deducts only the part of live grants not yet reflected in
its corresponding process measurement. The admission transaction accounts for
concurrent grants before the next sample. A refresh without measured growth
does not clear pending grants. Existing workspace reservations still cover
child allocations without a second charge. An invalid sample pauses new byte
growth without revoking existing grants. Resident and private bytes are
process-wide estimates, not per-allocation measurements or OS memory limits.
Windows selects Workstation automatically when it reports at least 30 GiB of
physical memory, allowing for hardware-reserved memory on 32 GiB systems.
An explicit application setting selects the process profile at startup.
When host pressure blocks a request, the existing monitor can reclaim idle
caches even if some headroom remains; borrowed allocations retain their grants.
Reader capabilities and physical-device admission control actual I/O concurrency.

## Candidate execution

The coordinator discovers candidates and prepares metadata. Independently
readable sources provide deferred open operations. Worker-owned source sessions
perform candidate reads, image analysis, browser database preparation, plugin
companion reads and parsing. Registry dependency preparation remains shared
within the run; containerd metadata requiring the coordinator connection follows
its existing owner. Local-disk access follows its serial reader policy.

The shared preload reader opens deferred dependency inputs during preparation.
Its existing bounded byte cache serves dependency fingerprinting and registry
preloading from the same acquired bytes. Candidate parsing retains deferred
worker execution.

Browser and plugin inputs preserve companion identity, encryption checks, byte
limits and complete-input checks. Image analysis uses the existing image parser.
Worker results reference writes already completed in the unpublished generation.
Systemd dependencies and nonseekable EVTX inputs with a known catalog size
precharge their input bytes, fill one bounded buffer and probe for excess data
without growing it. Buffered EVTX uses the same staged event visitor as
seekable EVTX, not a file-wide vector of parsed events.

Task and completion channels are bounded. Running input bytes and completed
results waiting for ordered application share the scheduler byte allowance:
256 MiB normally and 128 MiB under memory pressure. Result types report their
retained allocation estimate. The outstanding sequence window is bounded to
the selected worker count. Finishing computation releases its execution
slot; retained results remain counted until applied. Oversized inputs produce
the existing capability-limit outcome.

## Fjall writes

Independent artifact, timeline and lineage batches use
`SourceDatabase::write_batch_independent`. The vendored
`OptimisticTxDatabase::batch` submits the native atomic batch and records its
written keys in the existing optimistic transaction history. Read-modify-write
transactions therefore detect intervening native writes.

Each batch commits its actions and digest receipt atomically. Independent
artifact writes invalidate count markers in the same batch. Counts and cursor
revisions are rebuilt after workers finish. Catalog writes and read-dependent
updates retain their respective storage APIs. Fjall owns journal persistence,
memtable updates, flushing and compaction.

Native bulk sessions retain ownership until worker output, indexes, counts and
completion markers are durable. Catalog and timeline finalization use the
session's internal transaction entry points. Ordinary competing writes and
catalog sealing cannot enter an active session. Failed finalization retains the
incomplete-generation marker.

Partition enumeration writes into its caller's building generation. The owning
publication operation seals the completed catalog. Subsequent catalog edits
clone a building generation and publish it with the existing compare-and-set
operation.

Shared source stores serialize opens by path. Global registry locks protect
bookkeeping; database recovery, close waits and idle database destruction run
outside those locks. Borrowed handles and snapshots keep their database owner
alive through cache eviction and generation retirement.

RAW factories retain parsed mapping tables and reopen independent file handles.
The factory binds physical members before parsing and validates them around
reopening. Metadata and template-handle reservations remain owned by the factory
and borrowed readers. Native operation pages retain their output allocation
without duplicating it and release execution capacity after page evaluation.

## Runtime completion and publication

Activity workers retain the original read output while preparing its checkpoint
and sealed lineage pages. Preparation retry retains that output and its resource
owner. The coordinator commits activity state, receipt, checkpoint and projection
intent in one transaction.

The worker converts sealed page storage to a read-only owner before that success
transaction. Projection keeps validating its source scope. A later source
revocation preserves the committed receipt and checkpoint while recording the
activity's unavailability.

Each coordinator iteration publishes at most one lineage page and continues
dispatching independent ready work. Canonical and investigation projections use
the same retained page storage. Validation caches survive page-budget yields;
their existing connection, data-version, change-count and claim checks control
reuse. A successor becomes ready after its producer's publication completes.
Pending publication remains in the resident activity window until completion.

Lineage pages use buffered native batches. The final manifest uses `SyncAll`,
which persists preceding pages before the success transaction publishes their
reference. Recovery uses the authenticated manifest and existing projection
intent. Investigation write failures retain canonical facts and the existing
failed intent for recovery.

## Lifecycle coordination

Case projection has a coalesced case-owned coordination task outside the source
processing queue. Waiting for source producers consumes no source queue worker.
Actual projection work acquires its memory and CPU allowance.

Manual timeline rebuild keeps a bounded set of source requests in flight, sized
to host CPU capacity, then waits for their results. The managed queue continues
to enforce source mutation ownership. Cancellation and failure propagate through
the existing task and run identities.

## Acceptance

- Concurrent independent Fjall writers preserve exact records, snapshots and
  atomic batch receipts; overlapping read-dependent transactions report conflict.
- Source analysis owners serialize the same source and permit independent sources.
- Deferred image input opens on a worker and produces real parsed evidence.
- Ordered output remains deterministic and retains its allocation accounting.
- Real RAW activity workers, bounded windows, cancellation, publication failure
  and restart recovery retain exact receipts and release their resources.
- With one source queue worker, projection waiting and queued source work finish.
- Artifact retries preserve an already published timeline and its digest.
- Dependency fingerprinting and preloading open the same deferred input once.
- Unconfirmed generations cannot authorize checkpoint reuse.
- Prepared MD/LVM page reads perform no additional database opens.
- Affected tests use parallel Nextest. Debugger observations use WinDbg without
  production instrumentation. Debug-build timings describe regression runs;
  release throughput requires a separately controlled comparison.

The [dataflow lifecycle audit](dataflow-lifecycle-audit-2026-12-12.md) documents
the preparation, write, seal, receipt, query and retirement ownership boundaries
and their focused verification.

Focused verification records:

| Scope | Executed result |
|---|---|
| Android, native processing and Linux query targets | 34 passed; Android module reuse recheck: 5 passed |
| Deferred dependencies and a confirmed report query | 9 passed |
| Report confirmation regression group | 17 passed |
| Source revocation after successful activity publication | 1 passed |
| Confirmed generation, native Windows, registry errors, MD/LVM sessions and deletion ownership | 17 passed |
| Affected analysis, Runtime, application and evidence targets | Clippy passed with `-D warnings` |

Workspace acceptance requires a completed parallel Nextest run. Focused results
and incomplete workspace runs remain separate evidence.

The workspace run at `8efab493f` completed with 6650 passed, 6 failed and
276 skipped. The affected follow-up validates handle-free RAW mapping plans,
new catalog generations for search updates, event-based worker synchronization,
and publication-local reuse of validated activities, receipts and generations.
The dated lifecycle audit records each affected batch, debugger evidence and
the remaining publication cost boundaries. Current Debug timings do not
establish an isolated performance improvement.

## Auditing structure activities

Run the [activity query](../scripts/dev/pve-activity-audit.sql) from the repository
root against a case database in a dedicated SQLite session.

```sh
sqlite3 -readonly -batch -csv -header "<case>/app.db" ".read scripts/dev/pve-activity-audit.sql"
```

Each row groups one run and attempt by stage, operation and adapter. The run's
activity link names the producing run. The definition digest binds that activity
to the requested work. Count execution links and projection items separately
before joining them to activities, since both can have several rows per work key.
`canonical_items` counts completed execution projection items. `archive_facts`
counts facts in their registered archives. A page can represent many facts.

`job_seconds` covers the entire job and repeats across groups and attempts.
`first_link_offset_s` and `last_link_offset_s` locate ledger publications relative
to job start, with second precision. Groups without an execution link have null
offsets. Use the worker measurements for discovery, extraction and source reads
when attributing cost. Concurrent read times can overlap.

Baseline validation and the mutation fence for reuse must refer to the same
captured generation snapshot. Each processing receipt attests its own record
sets. `alreadyProjected` describes timeline projection state only. Compare
source revisions, generations, policies and verified record digests before
inferring equivalence across receipts or attempts.

## References

- [Rayon FAQ](https://github.com/rayon-rs/rayon/blob/main/FAQ.md): host-sized workers
  and distribution of independent work across idle threads.
- [Crossbeam bounded channels](https://docs.rs/crossbeam-channel/latest/crossbeam_channel/fn.bounded.html):
  finite message capacity and producer backpressure.
- `vendor/fjall-3.1.13/src/batch/mod.rs` and `src/tx/optimistic/`: native batch
  persistence, snapshot publication and transaction conflict ownership.
