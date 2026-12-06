# Native three-OSD RBD image

The three gzip images contain authored Ceph Reef 18.2.8 OSDs. Each original
1,258,291,200-byte image contains a native LVM PV with a 1 GiB BlueStore logical
volume. A temporary loopback Ceph cluster wrote the RBD image with three replicas.
The monitor used Reef 18.2.7.

The RBD image is 16 MiB, uses 4 KiB objects, and has no parent, snapshot,
encryption or optional image features. Its ext4 filesystem contains the shared
`btrfs-pool/oracle.bin` as `evidence.bin`. Native `rbd export` reproduced the
complete imported image byte for byte.

The complete image SHA-256 is
`0c1c9ce10993379574737bf7d8bb3e302ccf5bf5912fcc04bd32b8cbe5bbf8bf`.
The file SHA-256 is
`b2ab5867a14aaa6e9c51050667fe7417d01f4156bb84d263b01ce7ab69e9afa2`.

`image-info.json`, `osdmap.bin`, `osdmap.json`, the LVM reports and tooling
versions are native command output. `images.sha256` records each uncompressed
OSD image. `image.raw.gz` is the independently exported logical byte oracle.
