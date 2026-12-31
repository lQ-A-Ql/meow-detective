# Offline RADOS map reader

The `crush`, `denc`, and `osdclient/osdmap.rs` sources and `PoolFlags` come from
[`rados` 0.1.4](https://github.com/tchaikov/rados-rs/tree/0754039b00ffcc4132a7db0d0000adc03110c52c/rados).
The published package declares the MIT license. The library entry point exposes
the offline codecs and placement routines. Networking, authentication, the CLI
and the live cluster client are excluded.

Local integration uses `chrono` for portable timestamp display, the workspace
versions of `lru` and `pastey`, and the upstream `rados-denc-macros` package.
The decoder checks CRUSH collection sizes before allocating, propagates CRUSH
decode failures and rejects weight overrides the mapper cannot apply.
