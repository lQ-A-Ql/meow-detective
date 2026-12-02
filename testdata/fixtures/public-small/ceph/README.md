# Ceph Reef label metadata

`reef-label-prefix.hex` contains the unchanged 555-byte CRC-covered prefix used
by `crates/ceph-wire/tests/bluestore.rs::decodes_real_ceph_bluestore_tool_reef_label_oracle`.
The existing oracle records that Ceph Reef 18.2.8 `ceph-osd --mkfs` produced the
label and `ceph-bluestore-tool show-label` independently accepted it. The remaining
bytes in its 4096-byte label block are zero padding.

This fixture admits BlueStore label detection, native metadata candidate routing
and the existing label decoder. It contains no BlueFS superblock, journal,
RocksDB inventory or RADOS object content. Its label declares a 128 MiB device;
the label metadata alone cannot establish a complete OSD or successful catalog.
