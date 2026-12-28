# EVTX Dependency Decision

**Updated**: 2026-12-28
**Owner**: `artifacts-windows` maintainers
**Scope**: `artifacts-windows::evtx` structured-event adapter and local EVTX fork

## Resolved Decision

Meow~Detective keeps the bounded `artifacts-windows::evtx` structured-event
adapter, but no longer consumes the crates.io `evtx -> encoding`
dependency path. The workspace now points `evtx = 0.11.2` at the local patched
fork in `crates/evtx-patched`, and that fork replaces the unmaintained
`encoding = 0.2.33` dependency with `encoding_rs`.

The previous temporary `RUSTSEC-2021-0153` exception has been removed from
`deny.toml`. `Cargo.lock` no longer contains a package named `encoding`, and the
artifacts-windows dependency graph now contains:

- `evtx v0.11.2` from the workspace path `crates/evtx-patched`
- `encoding_rs v0.8.x`

`scripts/check-evtx-dependency-decision.ps1` is now an anti-regression guard: it
fails if the workspace stops using `crates/evtx-patched`, if the local fork stops
depending on `encoding_rs`, if `Cargo.lock` reintroduces `encoding`, or if this
decision record stops documenting the patched fork.

The workspace enables the fork's `multithreading` feature. The application
configures at most four parser workers: EVTX chunks are read sequentially from
the evidence reader and each bounded batch is parsed in parallel. This does not
introduce concurrent evidence reads and bounds parser memory to a small number
of 64 KiB chunks plus their decoded records.

The local fork also replaces `Read::read_to_end` chunk loading with an explicit
64 KiB read loop. An `Interrupted` evidence read is preserved as
`ChunkError::FailedToReadChunk` and mapped by the adapter to cancellation; it is
never retried indefinitely by the standard-library helper. Physical chunk
numbers are carried through parallel batches so diagnostics report the actual
EVTX offset rather than a batch-local index.

## Adapter Boundaries

The parser is still a narrow forensic adapter, not a general EVTX platform:

- Seekable evidence readers parse the complete EVTX stream without first
  copying the entire file into memory.
- Structured records are visited incrementally. The application projects and
  writes at most 256 records per batch inside one candidate transaction, and
  stores the output checkpoint in that same transaction.
- Candidate output digests use a bounded, order-independent accumulator rather
  than collecting and sorting every projected record in memory.
- Non-seekable fallback readers are limited to 16 MiB and reject larger EVTX
  candidates with an explicit warning.
- It persists only the event IDs and channel families listed by
  `artifacts-windows::evtx::SUPPORTED_EVENT_IDS`; it is not a general-purpose
  event-message renderer.
- Boot and shutdown results remain EventLog/User32 evidence, not absolute
  machine-state facts.
- Malformed, truncated, and oversized inputs produce warnings rather than
  fabricated records.
- A real `System.evtx` fixture covers the parser path.

The `serialized_records` integration target and the parser and README doctests
use the workspace's committed public `system.evtx` fixture. The `artifacts-windows`
tests exercise that fixture through the production parser path. The local library
omits upstream test modules that require files excluded from the registry package.

## Source provenance and patch boundaries

The base is the registry release `evtx 0.11.2`, published from upstream commit
`6adfa185789842d8d57f3542648563c0e96c11b8`. The original registry archive has
SHA-256 `775d27b3ad8889149c6b72e6101347a11b935b82049c40dd08fac06e777542c6`.
Both upstream license texts remain in `crates/evtx-patched/LICENSE-MIT` and
`LICENSE-APACHE`. The fork remains a workspace member at `crates/evtx-patched`
so its `serialized_records` target runs in the workspace test suite. The Rust
source guards identify this fork by its exact path and package name. The
dependency check verifies the workspace member, the normal dependency selected
by `artifacts-windows`, the upstream version and both license files.

Compared with that release, the functional patch surface is:

- `src/lib.rs`, `src/binxml/{ir,tokens,value_variant}.rs` and
  `src/evtx_parser.rs`: `encoding_rs` and strict ANSI conversion.
- `src/err.rs`, `src/evtx_file_header.rs` and `src/evtx_parser.rs`: preserved
  source I/O identity, bounded header/chunk reads, cancellation propagation,
  physical chunk identity across parallel batches, and later-chunk salvage.
- `src/utils/{byte_cursor,utf16}.rs`: shared UTF-16 handling, preservation of
  string whitespace and removal of unused conversion helpers.
- `src/binxml/array_expand.rs`: the existing array-expansion output guard.
- `Cargo.toml`, README and test configuration: library-only packaging, public
  fixture examples and the explicit `serialized_records` integration target.

The registry comparison also includes formatting and lint changes in the
`wevt_templates` modules and removal of upstream package files outside the
retained library. These files do not introduce another event-decoding path.
The complete vendor source register is in `docs/dependency-decisions.md`.

Remove this fork when a maintained upstream release provides the required
encoding, source-I/O, cancellation, chunk-identity and string-preservation
behavior, and the byte/stream regressions below pass through the same
`artifacts-windows` adapter. Replacing the source requires retaining both
license notices and reviewing every functional patch above.

## Validation entry points

- `cargo tree -p artifacts-windows -i encoding` reports no package named
  `encoding`; Cargo only suggests `encoding_rs`.
- `cargo tree -p artifacts-windows -i evtx` points to
  the workspace-local `crates/evtx-patched` package.
- `cargo tree -p artifacts-windows | Select-String -Pattern
  "encoding|evtx|encoding_rs"` shows `evtx` through the local path and
  `encoding_rs`.
- `cargo audit` and `cargo deny check advisories bans licenses sources` check
  the current advisory and license policy. Their results belong to each run.
- `cargo test -p artifacts-windows evtx` covers the real public EVTX fixture,
  buffered limits, seekable full-stream parsing, malformed input, and curated
  event projection.
- `cargo test -p evtx --test serialized_records` locks physical chunk identity
  across skipped chunks and parallel batches.
- `cargo test -p app-services seekable_evtx --lib` covers checkpoint replay and
  rollback of an injected persistence failure.
- `cargo clippy -p evtx -p artifacts-windows --all-targets -- -D warnings`
  checks the parser and adapter targets.

## Follow-Up

This decision removes the immediate `RUSTSEC-2021-0153` exception, but the
patched crate is still vendored source that must be maintained deliberately:

1. Re-check upstream `evtx` releases periodically and replace the local fork if
   a maintained permissive release removes the legacy dependency.
2. Keep the local fork minimal and avoid adding CLI, benches, or sample assets
   that are not needed by the bounded adapter.
3. Continue running the dependency guard, `cargo audit`, and `cargo deny` in CI.
4. Treat broader event semantics and additional channel fixtures as separate
   parser-roadmap work.
