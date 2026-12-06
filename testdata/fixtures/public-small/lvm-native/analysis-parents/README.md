# Native Artifact parent fixture

Generated with LVM2, mdadm and mke2fs using
`scripts/fixtures/generate-analysis-parent-native.sh`.
Both compressed PVs expand to 16 MiB. Each PV holds an 8 MiB linear LV.
The LVs form a native two-member MD RAID0 with 4 KiB chunks and metadata1.2.
The EXT4 filesystem contains generated bash history with two timestamped
commands, os-release metadata and the existing public MD byte oracle.

`bash-history.txt` and `os-release.txt` are independent debugfs readbacks.
The generator compares them with the original files before stopping the array.
`pvs.json`, `lvs.json`, `vgs.json` and `md-detail.txt` preserve native
identities and membership. `filesystem.sha256` records a complete kernel
device read. `compressed.sha256` authenticates both published PV files.
`generation.log`, `generated-at.txt` and `tool-versions.txt` retain generation
evidence. Generation and cleanup operate only on the script's owned devices.

The fixture supports actual parser execution and reverse traversal from its
Artifacts through the MD members, LVM object versions and both original PVs.
All fixture content is generated public test data under the included MIT license.
