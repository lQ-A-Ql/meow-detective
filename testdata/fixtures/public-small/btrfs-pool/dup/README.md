# Native Btrfs DUP content

`scripts/fixtures/generate-btrfs-dup.sh` creates this authored filesystem with
`mkfs.btrfs --rootdir`, using DUP for both data and metadata. The original device
is 256 MiB and is stored with gzip.

`btrfs check --readonly` verifies the filesystem. `btrfs restore` independently
exports `evidence.bin`, which matches the shared pool `oracle.bin` byte for byte.
`files.sha256` records the restored content digest. `chunks.txt` records both
physical copies of each DUP allocation.
