# Meow TAR entry-allocation admission

Upstream: `tar` 0.4.46 (crates.io checksum
`3f6221d9a6003c78398e3b239969f352578258df48c8eb051caadae0015bc840`).

The local extension lets a catalog reader admit the working allocations for
GNU long names, GNU long links, local PAX data, and sparse extent maps before
their buffers grow. The ordinary iterator does not require an admission
callback and keeps the upstream behavior. Holds are local to the affected
entry, not a charge for the complete TAR source.

The owner-side regression is in `crates/evidence-core/tests/archive_test.rs`.
