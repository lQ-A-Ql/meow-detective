set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
root="$repo/.codex-tmp/structure-runtime-production/stage-d-20261206/btrfs-native-dup"
mkdir -p "$root/tree" "$root/restored"
export TMPDIR="$root"
cp "$repo/testdata/fixtures/public-small/btrfs-pool/oracle.bin" "$root/tree/evidence.bin"
truncate -s 256M "$root/member.raw"
mkfs.btrfs --version > "$root/tool-versions.txt"
mkfs.btrfs -f -d dup -m dup --rootdir "$root/tree" "$root/member.raw" > "$root/mkfs.txt"
btrfs inspect-internal dump-super -f "$root/member.raw" > "$root/super.txt"
btrfs inspect-internal dump-tree -t chunk "$root/member.raw" > "$root/chunks.txt"
btrfs check --readonly "$root/member.raw" > "$root/check.txt" 2>&1
btrfs restore "$root/member.raw" "$root/restored"
cmp "$root/tree/evidence.bin" "$root/restored/evidence.bin"
(cd "$root/restored" && sha256sum evidence.bin) > "$root/files.sha256"
sha256sum "$root/member.raw" > "$root/images.sha256"
gzip -n -6 -c "$root/member.raw" > "$root/member.raw.gz"
