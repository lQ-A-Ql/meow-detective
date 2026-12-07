# Platform and checksum dependency integration

Source: crates.io `bbolt-rs 1.3.10`, upstream commit
`d51d0bc2f2f01a229187d48eb7e8440c127cf917`.

The local patch gates Unix-only mmap advice and locking APIs and the
platform-specific timeout/mlock option fields with their declared cfg aliases.
Bolt page decoding uses the upstream implementation. The FNV-1a checksum
provider is `fnv 1.0.7`, replacing `fnv_rs` and its unmaintained `paste`
dependency. The checksum input and algorithm remain unchanged; Go bbolt
fixtures verify both metadata pages and checksum rejection.

Read-only opening without freelist preloading also accepts NoFreelistSync
databases. Metadata validation and transaction selection remain unchanged;
read transactions traverse only live bucket pages. Writable opening and explicit
freelist preloading reject the absent-freelist sentinel before dereferencing it.
This follows upstream bbolt's read-only opening path in db.go.

`Bolt::open_ro_file` and `BoltOptions::open_ro_file` accept an owned `File`,
retain a shared file lock, and initialize the existing `FileBackend` directly.
Path opening and handle opening use the same mmap, metadata validation and
transaction implementation. `DbPath::OpenFile` records that the database has no
retained filesystem path; `file_path()` returns `None` for that variant.

Upstream: https://github.com/ambaxter/bbolt-rs
License: MIT, retained in LICENSE.
