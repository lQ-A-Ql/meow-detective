# Dependency Decisions

This document records non-trivial dependency license and sourcing decisions for the Forensics Workbench workspace. Each entry explains why a license was added to the `deny.toml` allow-list or why a dependency was accepted despite an advisory/ban.

## License decisions

### moka — emulation preflight result reuse

`emulation-services` uses `moka 0.12.16` with the `sync` feature and
default features disabled. Distribution selects MIT. Its notice is retained
in `crates/source-reconstruction/THIRD-PARTY-NOTICES`.

The synchronous cache coalesces concurrent fallible initialization through
`try_get_with`. The key binds the case, source, published generation manifest,
platform, evidence segment metadata and runtime epoch. A cache of 32 results
retains immutable preflight and guest-profile facts. Source identity is
checked before and after retrieval. Case retirement advances the epoch and
invalidates entries. Existing `lru` bounds request-local filesystem views.

The published API and MIT license were reviewed on 2026-11-26. Validation
uses actual imported images, concurrent production service calls and source
change rejection.

### Application runtime log files — std::fs rotating writer

The application previously used `flexi_logger 0.31.10` and `log` only inside
`crates/infrastructure/src/logging/file_writer.rs`. It has been replaced by a
direct `std::fs` size-based JSONL rotating writer (`runtime_rCURRENT.jsonl` ->
`runtime_r00000.jsonl`) with explicit handle release before Windows rename so
external sharing violations still surface in writer health until explicit
`reopen`. `flexi_logger` and `infrastructure`'s `log` dependency have been
removed; `tracing-appender` was not adopted because it does not perform
size-based rotation. (`log` remains in `[workspace.dependencies]` solely for
`crates/evtx-patched`.)

### Cache and Windows FFI boundaries

- **Caches (`lru` vs `moka`)**: `lru` backs small single-threaded or externally
  mutex-guarded caches (`query_sources`, `search_service`, `emulation_plan`,
  `evidence-access`, `source-reconstruction`, `structure-runtime`). `moka`
  (`sync` feature) is restricted to `evidence-access/src/lvm/mapping_cache.rs`
  (128 MiB byte-weighted + TTI cache) and
  `emulation-services/src/emulation_plan/preflight_cache.rs` (concurrent
  fallible `try_get_with` coalescing).
- **Windows bindings**: The workspace uses `windows-sys = "0.61"` exclusively
  across all crates (including `infrastructure::windows_platform`,
  `emulation-services`, and `dokan-adapter`). The `windows = "0.58"` crate has
  been removed from the workspace. `winapi = "0.3.9"` remains solely in
  `dokan-adapter` to match the callback signatures of `dokan = "0.3.1"`.

### indicatif — task progress estimates

The task-progress implementation uses `indicatif 0.18.6` under the MIT license.
The workspace dependency is consumed by `source-kernel`. Its hidden progress
bar supplies the smoothed processing rate and remaining-time estimate.
The task reporter provides stage weights, independent heartbeats, sequence
numbers and the measurement thresholds used by the desktop interface.

The resolved supporting packages are `console 0.16.6` and `unit-prefix 0.5.2`
under MIT, and `encode_unicode 1.0.0` under MIT OR Apache-2.0.
The license, advisory, source and dependency-ban checks passed on 2026-11-24.
The workspace resolves Tauri's `cookie` dependency to `0.18.3` for the current
advisory policy. Upstream references are the
[indicatif API](https://docs.rs/indicatif/0.18.6/indicatif/struct.ProgressBar.html),
[MIT license](https://github.com/console-rs/indicatif/blob/main/LICENSE) and
[RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0594.html).

### tinybmp — shared BMP decoding

- **Date**: 2026-11-23
- **Owner**: Image Inspection Maintenance
- **Version**: `0.7.0`, pinned registry source with a reviewed local patch.
- **License**: MIT OR Apache-2.0; distribution selects MIT, already permitted
  by `deny.toml`. Upstream copyright and both license files remain in
  `vendor/tinybmp-0.7.0`; the application notice is
  `crates/image-inspection/THIRD-PARTY-NOTICES`.
- **Use**: One native header parser serves bounded metadata inspection and
  RGB/index-domain row analysis. Raw indices, original row order and padding
  remain available through the upstream API.
- **Patch**: Expose metadata-only header access, validate color planes,
  palette size and pixel-data offset, and share checked layout-length
  calculation with `RawBmp`. Exact source provenance and modifications are in
  `vendor/tinybmp-0.7.0/LOCAL-PATCH.md`.

### sysinfo — process execution ownership

- **Date**: 2026-11-22
- **Owner**: Source Lifecycle Maintenance
- **Version**: `0.40.4`, `system` feature, default features disabled.
- **License**: MIT, covered by the existing `deny.toml` policy.
- **Use**: Query PID and process start time before reclaiming an abandoned
  persisted execution attempt. A targeted process refresh does not request
  command-line arguments, environment variables, CPU, memory, or task lists.
- **Redistribution**: Preserve the copyright and license notice in
  `crates/source-kernel/THIRD-PARTY-NOTICES` with source and binary distributions.
- **Validation**: Actual child-process exit detection and scoped task queue tests.

Sources: [upstream MIT license](https://github.com/GuillaumeGomez/sysinfo/blob/main/LICENSE),
[process identity API](https://docs.rs/sysinfo/0.40.4/sysinfo/struct.Process.html),
[targeted refresh API](https://docs.rs/sysinfo/0.40.4/sysinfo/struct.ProcessRefreshKind.html).

### CDLA-Permissive-2.0

- **Date**: 2026-06-21
- **Owner**: Registry Quality Maintenance
- **Crates**: `webpki-root-certs`, `webpki-roots`
- **License**: CDLA-Permissive-2.0
- **Decision**: Allowed
- **Reason**: These crates ship Mozilla/webpki root certificate data as a data bundle. The CDLA-Permissive-2.0 license is a data-specific permissive license that permits unrestricted use, modification, and distribution. The data is not executable code and does not impose copyleft or network-use obligations. It is pulled transitively by `rustls` / `tauri` networking stacks.
- **Review cadence**: Re-evaluate on each monthly dependency audit or when the root-cert data crate license changes.

## Windows artifact parsers — 2026-11-13

Owner: Parser Maintenance. The application uses released, read-only parser libraries for
Windows shell artifacts and ESE metadata. Versions are pinned in the workspace manifest.

| Package | Version | Application use | License |
|---|---|---|---|
| trash-core | 0.3.2 | Windows Recycle Bin index records, Windows feature only | Apache-2.0 |
| sootmark-shell | 0.3.0 | Shell Link, AutomaticDestinations and CustomDestinations | MIT OR Apache-2.0 |
| sootmark-imagecache | 0.1.0 | Windows thumbnail cache entries and checksum diagnostics | MIT OR Apache-2.0 |
| sootmark-ese | 0.1.1 | Typed ESE header metadata for SRU | MIT OR Apache-2.0 |

The adapters preserve evidence file identity and FILETIME precision. They do not execute
Shell Link targets or invoke ESE recovery. Recycle Bin versions 1/2, thumbnail cache
versions 20/21/30/31/32, two Shell Link variants and both Jump List containers have
committed public fixtures. Fixture origins, redistribution licenses, SHA-256 values and
independent expected fields are in
`testdata/fixtures/public-small/windows-parsers/README.md` and `expected.json`.
The SRU scope remains database-header metadata.

Published sources: [trash-core](https://github.com/SecurityRonin/trash-forensic),
[sootmark-shell](https://github.com/Sootmark/shell),
[sootmark-imagecache](https://github.com/Sootmark/imagecache),
[sootmark-ese](https://github.com/Sootmark/ese).
Their minimum Rust versions are 1.96, 1.80, 1.80 and 1.80 respectively; the workspace
toolchain is 1.99.0. The existing dependency license policy covers these licenses.

## Advisory review — 2026-11-19 (chrono family unmaintained)

Owner: Dependency Maintenance. RustSec issued RUSTSEC-2026-0543 (`chrono`) and
RUSTSEC-2026-0555 (`chrono-tz`) on 2026-11-17. Both are INFO/unmaintained advisories,
cover all versions, and have no patched release.

`chrono 0.4.45` is the workspace-wide timestamp type used by domain, transport,
artifacts, analysis, import, and Ceph code. `chrono-tz 0.10.4` is used only by
analysis-core Linux timezone resolution. Disposition: time-bounded exceptions in
`deny.toml` through 2027-06-30; both crates are maintenance-only findings with no
known exploitable vulnerability. Replacement is deferred to one coordinated
chrono-to-jiff/time migration so the timestamp representation and IANA timezone
database change together; no safe upgrade exists today. New direct `chrono` usage
must be reviewed against that migration rather than extending this exception.

Validation: `cargo tree --locked --target x86_64-pc-windows-msvc -i chrono`,
`cargo tree --locked --target x86_64-pc-windows-msvc -i chrono-tz`,
`cargo deny check advisories bans licenses sources`, and
`scripts/check-deny-exceptions.ps1`.

## Advisory review — 2026-11-16

Owner: Dependency Maintenance. This review resolves the expired 2026-10-16 exceptions by
updating the upstream dependency path instead of renewing them.

### Resolved by tauri-utils refresh

`tauri-utils` was updated from 2.9.3 to 2.10.3 (compatible with the retained `tauri`
2.11.3 requirement `^2.9.3`). The new release requires `urlpattern` `^0.6`; the lockfile now
resolves `urlpattern` 0.6.0, which replaced the `unic-*` family with `icu_properties`.
Cargo.lock no longer contains any `unic-*` package, so RUSTSEC-2025-0075, RUSTSEC-2025-0080,
RUSTSEC-2025-0081, RUSTSEC-2025-0098 and RUSTSEC-2025-0100 no longer match the graph and
their `deny.toml` exceptions were deleted (`unused-ignored-advisory = "deny"` enforces this).

### Unmaintained dependency at the November review (resolved 2026-12-22)

The scoped upgrade to [Tauri 2.13.1](https://v2.tauri.app/release/tauri/v2.13.1/)
and [dialog 2.9.0](https://v2.tauri.app/release/dialog/v2.9.0/) moved the desktop
dependency graph off GTK 0.18. Neither target graph resolves `proc-macro-error`
and the lockfile no longer contains it or `proc-macro-error-attr`. The
RUSTSEC-2024-0370 exception was removed rather than renewed. Windows remains the
only shipped desktop platform; cargo-deny still checks both configured targets.

| Advisory | Resolved dependency | Exposure and disposition |
|---|---|---|
| [RUSTSEC-2024-0370](https://rustsec.org/advisories/RUSTSEC-2024-0370.html) | proc-macro-error 1.0.4 | Build-time only via glib-macros 0.18.5 / gtk3-macros 0.18.2 on the Linux GTK path of tauri 2.11.3. `cargo tree --locked --target x86_64-pc-windows-msvc -i proc-macro-error` prints nothing; Windows is the only shipped target. |

The second Low-severity renewal expired on **2026-12-16**. The GTK/Tauri
upgrade resolved the underlying dependency without a workspace macro patch.

Validation: `cargo update -p tauri-utils --precise 2.10.3`,
`cargo tree --locked --target x86_64-unknown-linux-gnu -i proc-macro-error`,
`cargo tree --locked --target x86_64-pc-windows-msvc -i proc-macro-error`,
`cargo deny check advisories bans licenses sources`, and `scripts/check-deny-exceptions.ps1`.

## Advisory review — 2026-10-16

Owner: Dependency Maintenance. The review preserves advisory checking for both configured targets; it does not change Cargo.lock or the default unmaintained-advisory enforcement.

### Withdrawn GTK3 advisories

Remove RUSTSEC-2024-0411 through RUSTSEC-2024-0420 from the exception list. The RustSec database records withdrawal on 2026-08-14 after GTK3 development resumed. The current cargo-deny scan reports all ten as advisory-not-detected; retaining them would conceal obsolete policy entries. See [RustSec GTK3 advisory](https://rustsec.org/advisories/RUSTSEC-2024-0419.html).

`unused-ignored-advisory = "deny"` now fails when an exception stops matching the dependency graph. This follows the [cargo-deny advisory configuration](https://embarkstudios.github.io/cargo-deny/checks/advisories/cfg.html#unused-ignored-advisory).

### Remaining unmaintained dependencies

| Advisory | Resolved dependency | Exposure and disposition |
|---|---|---|
| [RUSTSEC-2024-0370](https://rustsec.org/advisories/RUSTSEC-2024-0370.html) | proc-macro-error 1.0.4 | Linux-only build dependency of glib-macros 0.18.5 / gtk3-macros 0.18.2 in Tauri's GTK path; not present in the Windows target graph. |
| [RUSTSEC-2025-0075](https://rustsec.org/advisories/RUSTSEC-2025-0075.html) | unic-char-range 0.9.0 | rust-unic family reached through unic-ucd-ident -> urlpattern 0.3.0 -> tauri-utils 2.9.3. |
| [RUSTSEC-2025-0080](https://rustsec.org/advisories/RUSTSEC-2025-0080.html) | unic-common 0.9.0 | Same transitive URL-pattern/configuration path. |
| [RUSTSEC-2025-0081](https://rustsec.org/advisories/RUSTSEC-2025-0081.html) | unic-char-property 0.9.0 | Same transitive URL-pattern/configuration path. |
| [RUSTSEC-2025-0098](https://rustsec.org/advisories/RUSTSEC-2025-0098.html) | unic-ucd-version 0.9.0 | Same transitive URL-pattern/configuration path. |
| [RUSTSEC-2025-0100](https://rustsec.org/advisories/RUSTSEC-2025-0100.html) | unic-ucd-ident 0.9.0 | Same transitive URL-pattern/configuration path. |

These are informational unmaintained advisories without patched releases, rather than findings with a published CVSS score. Project classification: **Low maintenance risk** for the reviewed dependency paths. This is a contextual exposure assessment, not a claim that the crates are free of vulnerabilities.

The rust-unic path is part of Tauri capability/configuration URL-pattern handling, not evidence decoding. The shipped default capability is local to the main application window and declares no remote capability URLs. Reassess severity before introducing untrusted/user-provided remote capability patterns, using these crates in evidence parsing, or enabling another dependency path.

Under the [dependency advisory policy](dependency-advisory-policy.md), this is the first self-approved Low-severity renewal. All six exceptions name Dependency Maintenance and expire on **2026-11-15** (30 days after review). At the next review, replace the upstream dependency path or escalate any further renewal; do not silently extend the dates again. Re-review the GTK build path for any Linux desktop distribution.

Validation uses `cargo tree --locked --target x86_64-pc-windows-msvc -i unic-ucd-ident`, `cargo tree --locked --target x86_64-unknown-linux-gnu -i proc-macro-error`, the current RustSec database, `cargo deny check advisories bans licenses sources`, and `scripts/check-deny-exceptions.ps1`.

## Evidence decoding providers reviewed on 2026-11-25

| Dependency | License | Enabled surface | Evidence-processing use |
|---|---|---|---|
| `ssh-key = 0.6.7` | MIT OR Apache-2.0 | `std`, `ecdsa` | RustCrypto OpenSSH key, authorized_keys and known_hosts decoding. Public fingerprints, comments and configuration options are retained in Linux artifacts. |
| `compcol = 0.8.0` | MIT | `std`, `lznt1` | LZNT1 decoding on non-Windows hosts through its streaming `DecoderReader`, with a caller-enforced compression-unit output bound. |
| Existing `windows-sys = 0.61.2` | MIT OR Apache-2.0 | `Wdk_Storage_FileSystem` | Windows LZNT1 and XPRESS Huffman decompression through ntdll. Workspace size is requested from the provider, and the output length is checked. |

The provider versions and features are declared in workspace dependencies. The
Windows NTFS reader uses the native LZNT1 provider. A test decodes the same input
with the portable provider and compares every output byte, then checks output
overflow and truncated-input rejection. Complete reads, range reads and
seekable NTFS streams share the compression-unit mapping.

The review used the tagged `RustCrypto/SSH` `ssh-key/v0.6.7` Cargo manifest and
key/configuration APIs, the published `compcol 0.8.0` Cargo manifest and LZNT1
decoder implementation, and the Microsoft `RtlDecompressBuffer`,
`RtlDecompressBufferEx` and `RtlGetCompressionWorkSpaceSize` specifications.

## Storage profile admission reviewed on 2026-11-28

`rust-fs-btrfs = 0.10.2` remains the existing MIT native provider.
The reviewed surface comprises `Filesystem::mount_pool`, checked superblock
selection, chunk profiles/mappings and checksum-verified file reads.
`rust-fs-core = 0.3.14` supplies the existing read-only `BlockRead` interface.
Dependency aliases and versions are centralized in workspace dependencies.
No new native-format decoder or runtime dependency is introduced.

The application admits complete Btrfs device sets only, with SINGLE, DUP, RAID0,
RAID1 and RAID10 bounded by their public native-content oracles. Dataset creation
uses Linux Btrfs and mdadm tooling; the Rust runtime only reads the results.
Members bind FSID, devid, device UUID, generation, geometry, fixed source revisions
and native mapping digest. Unsupported profiles and incomplete sets fail closed.

The separate ZFS candidate remains `lamzfs 0.1.4`, inspected at
`1e0364887921416c2734d9c86fca57cd115fdf17`. Its Cargo manifest declares MIT;
LICENSE-MIT and NOTICE describe the MIT election for the vendored rzfs decoders.
The reviewed APIs are read-only pool import, dataset namespace and file reads.
The README and OpenZFS fixture manifest constrain its native layouts and features.
It is not added to this workspace: project-level pool lifecycle, source attribution,
range authorization and complete native-content acceptance remain required before
ZFS capability admission.

### blake3 — internal identities and integrity

The workspace pins upstream `blake3` for stable internal IDs, immutable
Fjall catalog contents, private lineage pages, and temporary replay checks.
Only the catalog enables the `rayon` feature: full 1 MiB windows are sent
in order to one BLAKE3 stream through a shared two-thread pool. Short IDs
and private pages do not start parallel work.

The catalog seal and private lineage page kind identify the new format.
Use fresh imports after the change; existing IDs and seals are not
rewritten. Explicit SHA-256 evidence fields, report digests, published
archive proof commitments and image-format checksums remain unchanged.

#### Production hash inventory

| Boundary | Algorithm | Used when |
| --- | --- | --- |
| Internal canonical IDs and fingerprints (nested source IDs, case projection inputs, queued evidence tasks, host I/O grouping and Registry preview) | BLAKE3-256 | When identifying an input, assigning an ID or deciding whether a result can be reused. |
| LVM mappings and correlation snapshots | BLAKE3-256 | When deriving cache keys; do not confuse these keys with a digest of raw evidence. |
| Analysis candidates, their log/database companions and extraction dependencies | BLAKE3-256 | On discovery or preparation. A candidate with no matching companion retains its existing fingerprint. Dependency byte changes still invalidate reuse; raw password material is not included in the fingerprint. |
| Immutable catalog, generation manifest, batch receipts, parser summaries, private result manifests, import handoffs, private lineage pages and manifests, native trace records and replay spool | BLAKE3-256 | At seal/write and when verifying stored bytes. Only the catalog uses 1 MiB parallel windows. |
| Storage plans, source metadata, work definitions, page checkpoints, scope identities and query bindings | BLAKE3-256 | A new mapping or input revision changes the associated version and dependent identity. |
| Evidence digests, public proof/receipt fields (including archive Merkle commitments), report/export and declared SHA-256 request/receipt contracts | SHA-256 | At acquisition or explicit verification, publication, export or request registration, as defined by each contract. A field declared SHA-256 never stores a BLAKE3 value. |
| User-selected content hashing | MD5, SHA-1, SHA-256, SM3 | When the user requests an algorithm for file/content hashing. |
| On-disk format verification | EWF Adler-32, ext4 journal CRC32C, BlueStore XXH32/XXH64 and CRC32C variants | During parsing/validation according to the input format, not selected by the application. |
| Format-defined security primitives (e.g. BitLocker derivation) | Unchanged | As prescribed by the format. |

For internal structured fingerprints use `canonical_blake3`; the existing
`canonical_identity_digest` function is SHA-256 and is reserved for
SHA-256 contracts. The cleanup does not add dual algorithms or migrate
old database contents.

Private lineage page bindings use BLAKE3 as well. The writer and a
reopened, verified manifest each compute the binding once, and reuse it
for every page lookup. The page payload is still verified on every read.
Artifact and timeline pagination use BLAKE3 to bind an opaque cursor to
its source generation set; pre-change cursors must be restarted.

File-search cursors use BLAKE3 for the source set and request fingerprints.
A continuation that passes validation reuses its request fingerprint.
Application-log cursors bind the filter with BLAKE3 as well. These old
cursors must restart.

The shared opaque pagination envelope uses BLAKE3 (v2); old in-flight
cursors must restart at the first page. The cursor digest is a checksum,
not an authorization credential. Systemd preloads use one BLAKE3 stream
with length-framed input, and E01's in-memory offset pages use BLAKE3 on
both sides of the existing readback check. EWF Adler-32 and evidence
digests are unchanged. Derived RBD/Btrfs IDs and content-index staging
keys are generated using BLAKE3; regenerate those artifacts rather than
falling back to legacy internal keys. Btrfs publication reuses the plan
fingerprint from registration. Structure run query versions use
BLAKE3, while the persisted request SHA-256 remains part of the binding.
Fjall batch receipts use `batch/blake3-v1/` and the generation seal uses
`source-generation-blake3-v2`. The immutable payload and outer manifest
use BLAKE3. Storage format 2 requires a fresh case and import. Existing
case manifests are checked before opening the case database. A private
result manifest uses BLAKE3 while the output named by the public receipt
continues to use SHA-256.

## Vendored source register — 2026-12-27

The registry archives below were compared with the local sources. Commit IDs
come from each archive's `.cargo_vcs_info.json`; archive digests identify the
unmodified published input. Skia uses its separately pinned source file.
Every listed license text remains beside its local source. A dependency
update reviewer from the owning crate maintains the corresponding patches.

| Local source | Upstream version and commit | Retained license | Owner |
|---|---|---|---|
| `crates/evtx-patched` | EVTX 0.11.2 · `6adfa185789842d8d57f3542648563c0e96c11b8` | MIT and Apache-2.0 | `artifacts-windows` |
| `vendor/bbolt-rs` | bbolt-rs 1.3.10 · `d51d0bc2f2f01a229187d48eb7e8440c127cf917` | MIT, including the bbolt and object-pool notices in `LICENSE` | `containers-bolt` |
| `vendor/fjall-3.1.13` | Fjall 3.1.13 · `cfcdce3ef8425c1877e45e9b3ab88ed667132d92` | MIT and Apache-2.0 | `persistence-fjall` |
| `vendor/gif-0.14.2` | gif 0.14.2 · `a0127e2acbef333398414bb61d097c19c1b09d8a` | MIT and Apache-2.0 | `evidence-access` |
| `vendor/ico-0.6.0` | ico 0.6.0 · `436291282e1a23954b69fcfe65d87c39928e76fa` | MIT | `evidence-access` |
| `vendor/image-webp-0.2.4` | image-webp 0.2.4 · `08b57d473c90148dd4b37a075df365afc3dfcc2b` | MIT and Apache-2.0 | `evidence-access` |
| `vendor/iscsi-target` | iscsi-target 1.0.0 · `500000eddf97d8df83ec82e9f40f9050769466b0` | MIT and Apache-2.0 | `physical-mount` |
| `vendor/jpeg-decoder-0.3.2` | jpeg-decoder 0.3.2 · `eb2d7c0f6a2d0298aba7a7f8b9ca1440353e8f8c` | MIT and Apache-2.0 | `evidence-access` |
| `vendor/kamadak-exif-0.6.1` | kamadak-exif 0.6.1 · `ba531e6bb523bf7c01849cf8e679beff4ef960b0` | BSD-2-Clause | `evidence-access` |
| `vendor/rust-fs-btrfs` | rust-fs-btrfs 0.10.2 · `6d7a1dbeb5b95d7e9f2713dc37c4f68875dce7c5` | MIT | `fs-btrfs` |
| `vendor/skia-jpeg-scanner` | Skia · `5dac00a4477109740abe5c69150db2beb4379d8d` | BSD-3-Clause | `evidence-access` |
| `vendor/tar-0.4.46` | tar 0.4.46 · `fc459c149f83bf4daceaa52e17d351989002e1a9` | MIT and Apache-2.0 | `evidence-core` |
| `vendor/tinybmp-0.7.0` | tinybmp 0.7.0 · `4b307a814d5b97a08d9d9ca6d2b98c4778446ae5` | MIT and Apache-2.0 | `evidence-access` |

| Published archive | SHA-256 |
|---|---|
| evtx 0.11.2 | `775d27b3ad8889149c6b72e6101347a11b935b82049c40dd08fac06e777542c6` |
| bbolt-rs 1.3.10 | `68560a833d007384929c38298ebf024937fd7665495b9bbb1b0a8d46ec8f7475` |
| fjall 3.1.13 | `6e98f7212d748b723dcfbd43d5f166958945ad2c05ad4537fb99bcda42ad8a96` |
| gif 0.14.2 | `ee8cfcc411d9adbbaba82fb72661cc1bcca13e8bba98b364e62b2dba8f960159` |
| ico 0.6.0 | `d75e94d66081e4d8dcd098bd8dc5254800fea14a26389b298410158d834de167` |
| image-webp 0.2.4 | `525e9ff3e1a4be2fbea1fdf0e98686a6d98b4d8f937e1bf7402245af1909e8c3` |
| iscsi-target 1.0.0 | `7cb6539807113901fe4ec599f9c9fc01ad155f9966fb0725c0176b01b54e0f71` |
| jpeg-decoder 0.3.2 | `00810f1d8b74be64b13dbf3db89ac67740615d6c891f0e7b6179326533011a07` |
| kamadak-exif 0.6.1 | `1130d80c7374efad55a117d715a3af9368f0fa7a2c54573afc15a188cd984837` |
| rust-fs-btrfs 0.10.2 | `c1a86855a12541025d706b2fac6042601877591fbeec66b45f10baef8629c943` |
| tar 0.4.46 | `3f6221d9a6003c78398e3b239969f352578258df48c8eb051caadae0015bc840` |
| tinybmp 0.7.0 | `acb540c3e6f049f914d9c3eaf86ca415e264cf42d2b25bb5c24241af1a1e3aea` |

The Skia input is `experimental/rust_jpeg/ffi/jpeg_segment_scan.rs` at the
listed commit. Its source SHA-256 is
`c68fe5460aa067ab1a80b49718438b36990c77b89189db447421580adef4ae8f`;
the packaged `src/lib.rs` has the same bytes. `UPSTREAM.md` records the source.

| Source | Maintained patch surface and replacement condition | Owner regression |
|---|---|---|
| EVTX | Strict `encoding_rs`, source-I/O identity, cancellable header/chunk reads, absolute chunk numbering, string preservation and array-expansion guard; library packaging and public-fixture tests. Replace after upstream supplies these behaviors. The full boundaries are in `docs/evtx-dependency-decision.md`. | `evtx --test serialized_records`; `artifacts-windows --lib evtx`; `app-services --lib seekable_evtx` |
| bbolt-rs | Windows mmap/locking cfg, FNV provider substitution, owned read-only file opening and NoFreelistSync handling; associated borrow/lifetime and lint adjustments. Replace when upstream supports the same Windows and owned-file paths and preserves metadata/checksum rejection. See `PLATFORM.md`. | `containers-bolt --test go_bbolt --test opened_file --test worker_protocol` |
| Fjall | Native atomic batches with optimistic conflict tracking, bounded journal buffers, batch preallocation, history cleanup and worker joining on shutdown. Replace when upstream has these APIs and releases Windows handles before publication. See `MEOW-PATCHES.md` and `LOCAL-PATCH.md`. | `persistence-fjall --test native_write_session --test concurrent_analysis_outputs --test process_recovery` |
| gif | Public streaming-decoder options for bounded structural inspection. Replace when the upstream public API exposes the same block events without pixel decoding. See `LOCAL-PATCH.md`. | `evidence-access --lib gif_native` |
| ico | Shared directory/metadata entry point, count admission and payload-range checks. Replace when upstream exposes bounded metadata inspection with the same spans. See `LOCAL-PATCH.md`. | `evidence-access --lib ico_native` |
| image-webp | Native RIFF inspection, shared dimensions, declared-end scanning, wide odd-length arithmetic and VP8L boundary handling. Replace when upstream provides equivalent inspection and boundary behavior. See `LOCAL-PATCH.md`. | `evidence-access --lib webp_native` |
| iscsi-target | Write protection, pre-bound listener, Data-In residual/status handling and connection-error reporting. Replace after equivalent upstream protocol behavior passes the Microsoft Initiator check. See `MEOW_PATCH.md`. | `physical-mount --test iscsi_pdu_compatibility`; opt-in `windows_integration` |
| jpeg-decoder | Shared SOF dimension inspection, exposed marker classification and target-cfg adjustments. Replace when the upstream public metadata API preserves these checks without raster decoding. See `LOCAL-PATCH.md`. | `evidence-access --lib jpeg_native` |
| kamadak-exif | Native TIFF/EXIF allocation limits and visited storage end, with associated syntax updates. Replace when upstream exposes the same limits and source extents. See `LOCAL-PATCH.md`. | `evidence-access --lib tiff_native` |
| rust-fs-btrfs | Committed-generation read-only mounting with an unreplayed-log limitation, bounded node/block caches, manifest adjustments and unused-constant removal. Replace when upstream exposes equivalent committed-state mounting and memory limits while preserving the limitation report. | `fs-btrfs` affected read-only and pool tests; retain private Btrfs oracles |
| Skia scanner | Unmodified pinned Rust scanner with a local Cargo wrapper. Replace when a maintained package supplies the same incremental scanner and source-range behavior under the retained license. | `evidence-access --lib jpeg_native` |
| tar | Entry-allocation admission for GNU long names/links, local PAX and sparse maps; library packaging. Replace when upstream supplies equivalent allocation hooks and keeps ordinary iteration unchanged. See `MEOW-PATCH.md`. | `evidence-core --test archive_test` |
| tinybmp | Shared native header inspection, palette/plane checks and image extent calculation. Replace when upstream exposes equivalent bounded header metadata. See `LOCAL-PATCH.md`. | `evidence-access --lib image_structure` BMP cases |

The named tests are update gates. Hardware and private-sample entries remain
opt-in and require their documented fixtures. A source replacement must retain
the notices, update the workspace source mapping and this register, and pass
the affected owner gates before the local copy is removed.
