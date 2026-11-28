# Native cross-PV LVM2 / MD RAID0 / EXT4 fixture

Generated with the real Linux device-mapper, LVM2 2.03.31, mdadm 4.6 and
mke2fs/debugfs/e2fsck 1.47.4 under WSL Linux 6.6.114.1. The generator is
`scripts/fixtures/generate-lvm-md-cross-pv-native.sh`; run it as root on Linux
with a new destination directory. All intermediate files are confined to its
unique repository-owned `.codex-tmp/g05-lvm-md-cross-pv-*` directory.

The fixture contains generated public test data, with no private evidence.
The fixture bytes, oracle files and native command output are licensed under
the included MIT license. Native tools are required only during generation.
The retained images contain native UUIDs and timestamps, so regeneration
produces new image digests. The evidence file contents are deterministic.

## Geometry

Both `pv-0.raw.gz` and `pv-1.raw.gz` expand to 33,554,432 bytes (32 MiB).
The extent size and PV data start are both 1,048,576 bytes. PV 0 has one
metadata area; PV 1 has zero metadata areas. The VG contains exactly two
16,777,216-byte linear LVs. Each member changes physical PV at logical
byte 8,388,608:

| LV | Logical extent range | Physical PV | Physical extent range |
| --- | --- | --- | --- |
| member0 | 0 through 7 | pv-0 | 0 through 7 |
| member0 | 8 through 15 | pv-1 | 0 through 7 |
| member1 | 0 through 7 | pv-1 | 8 through 15 |
| member1 | 8 through 15 | pv-0 | 8 through 15 |

`lvs.json` contains the four original native segment records under
`report[0].seg`; `pvs.json`, `vgs.json`, `vg-metadata.txt` and both
`member-*.dm-table.txt` files retain the native identities and mappings.

The two LVs are the members of a native MD RAID0 array with metadata 1.2,
4,096-byte chunks, original layout, and a 1,048,576-byte data start in each
member. The complete MD device is 31,457,280 bytes (30 MiB). The stripe row
starting at MD byte 14,680,064 (14 MiB) switches to the second segment on
both members: member0 starts at MD byte 14,680,064, and member1 starts at
MD byte 14,684,160. `geometry.json` records these byte counts and the exact
oracle ranges.

## Native readback oracles

`md-readback.raw.gz` is a complete read from the active kernel MD device,
including the EXT4 filesystem and all bytes through the end of the device.
Its uncompressed SHA-256, also retained in `md-readback.sha256`, is:

```text
120e0787dfd4c42c09b97c85df2ff146b37341d1cdbbd94a81d188f97ab1fb49
```

The EXT4 `/evidence.bin` file contains 786,432 newline-terminated records,
from `cross-pv-evidence-00000000` through `cross-pv-evidence-00786431`.
Its size is 21,233,664 bytes, and its SHA-256 in `files.sha256` is:

```text
0511250ddb3c0739f369c8b318bec2a0c26707981bdd020e9f2bcde9268bb3e9
```

The generator compares the complete `debugfs` readback with the input file.
`evidence-readback.sha256` retains the independent readback digest.
`evidence-stat.txt` retains the native inode and EXT4 extents. Its
1,024-byte filesystem blocks include the extent 8,434 through 16,384,
which crosses the MD boundary at block 14,336.

Three additional binary oracles retain unaligned reads of 16,386 bytes:

| Oracle | Device coordinate start | Exclusive end |
| --- | --- | --- |
| `md-boundary.bin` | MD byte 14,671,871 | 14,688,257 |
| `member-0.boundary.bin` | member0 byte 8,380,415 | 8,396,801 |
| `member-1.boundary.bin` | member1 byte 8,380,415 | 8,396,801 |

`boundaries.sha256` hashes these exact native reads. `images.sha256`
hashes the uncompressed PV images; `compressed.sha256` hashes the three
published gzip files. The PV images were captured after stopping the MD
array and deactivating the VG, before removing the owned VG and loops.

## Retained native output

`generation.log` contains the complete successful generator transcript,
including resource cleanup. `tool-versions.txt` retains the tool versions;
`generated-at.txt` retains the generation timestamp in UTC. Native tool
timestamps retain the generating environment's timezone.

`md-detail.txt`, `md-export.txt` and both `member-*.examine.txt` files
describe the active native array before shutdown. `mke2fs.txt`,
`ext4-superblock.txt`, `evidence-stat.txt` and `debugfs-readback.txt` retain
the filesystem creation and inspection output. `e2fsck.txt` records all
five successful read-only filesystem checking passes.

The generator limits all LVM operations to its two explicitly allocated
loop devices and uses a private LVM configuration. Cleanup stops only its
named MD array and VG and checks every loop's backing file before detach.
The complete native readback supplies the expected byte oracle for
application mapping tests; Cargo tests are maintained separately.
