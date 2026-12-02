# Native descriptor identity fixtures

These descriptor files are byte-for-byte copies of existing successful public-fixture
cases created before the `CollectionInput` migration. The physical input fields are
the original bare `SourceContent` records. The original source paths and snapshot
timestamps are retained because they participate in each stored mapping digest.
Tests deserialize these files and verify their fingerprints; they never open the
recorded host paths.

| Format | Original mapping SHA256 | Descriptor bytes SHA256 |
| --- | --- | --- |
| MD | `0d919fe0d6b019902b50af3c63ff0d2f3bfce6ff3d216994d83e1ae4e96f2e0e` | `5de0851ad59cc27e89807ce5471332ce770dc89147a0d8e886f1234fbd7ebcdf` |
| LVM | `2fec1e8242f43726416c7e1c0c47ac6b3e24a4716acccada5536c835ca9d06a9` | `bf5aed376ea4b3d08c613294517a139f00ca14a7f51c2ba615a6fceee2aad43e` |
| Btrfs | `88dd124a6d58655d5234141de5fa0921717670f41e8fcd84126a96171e21a7f7` | `b7d349c2c0bf14f848a2a2fe80932d7ccf7cd1bddefe603f51f0e526330d5ab0` |

The accompanying identity JSON records are exported from the same cases' actual
`storage_object_versions` and `source_revisions` rows. Tests reconstruct the
original object version with the unchanged descriptor fingerprint and require
the stored `metadataIdentity` to remain exactly the original version ID.

The original fixtures are public authored test data from `mdraid/raid0-ext4`,
`lvm-native/shared-ext4`, and `btrfs-pool/raid1`. The tests in
`source-reconstruction/tests/structure_legacy_native_readers.rs` separately open
actual native readers over fresh copies and preserve the existing complete-byte
oracles.
