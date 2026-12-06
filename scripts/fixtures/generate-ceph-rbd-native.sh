set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
root="$repo/.codex-tmp/structure-runtime-production/ceph-rbd-native"
mon=${CEPH_MON:-ceph-mon}
class_dir=${CEPH_CLASS_DIR:-/usr/lib/x86_64-linux-gnu/rados-classes}
if [[ -e "$root" ]]; then printf 'Fixture destination already exists: %s\n' "$root" >&2; exit 1; fi
mkdir -p "$root/run" "$root/tree" "$root/lvm"
export TMPDIR="$root"
export LVM_SYSTEM_DIR="$root/lvm"
config="$root/ceph.conf"
loops=()
groups=()
pids=()
cleanup() {
    for pid in "${pids[@]}"; do kill -TERM "$pid" 2>/dev/null || true; done
    for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
    for vg in "${groups[@]}"; do vgchange --activate n "$vg"; done
    for device in "${loops[@]}"; do losetup -d "$device"; done
}
trap cleanup EXIT
cluster=$(uuidgen)
printf '%s\n' '[global]' "fsid = $cluster" \
    'auth cluster required = none' 'auth service required = none' 'auth client required = none' \
    'mon host = 127.0.0.1:17999' 'public network = 127.0.0.0/8' 'cluster network = 127.0.0.0/8' \
    'public addr = 127.0.0.1' 'cluster addr = 127.0.0.1' \
    "run dir = $root/run" "log file = $root/run/ceph.\$name.log" \
    'admin socket =' "pid file = $root/run/ceph.\$name.pid" 'log to stderr = false' \
    '[osd]' 'objectstore = bluestore' 'osd memory target = 268435456' \
    'osd memory target autotune = false' 'bluestore block db size = 67108864' \
    'bluestore min alloc size = 4096' 'bluestore cache size = 67108864' \
    'osd op num shards = 1' 'osd op num threads per shard = 1' \
    'osd crush update on start = false' "osd class dir = $class_dir" \
    'osd fast shutdown = false' '[client]' 'rbd default features = 0' > "$config"
ceph-osd --version > "$root/tool-versions.txt"
"$mon" --version >> "$root/tool-versions.txt"
monmaptool --create --fsid "$cluster" --add staged 127.0.0.1:17999 "$root/monmap"
mkdir "$root/mon"
"$mon" --mkfs --no-mon-config -c "$config" --id staged --mon-data "$root/mon" --monmap "$root/monmap"
"$mon" -f --no-mon-config -c "$config" --id staged --mon-data "$root/mon" > "$root/mon.stdout" 2>&1 &
pids+=("$!")
timeout --kill-after=5 60 ceph -c "$config" status --format json > "$root/initial-status.json"
for index in 0 1 2; do
    raw="$root/osd-$index.raw"
    truncate -s 1200M "$raw"
    loop=$(losetup --find --show "$raw")
    loops+=("$loop")
    vg="forensic_stage_d_${$}_$index"
    lvm_config="devices { filter = [ \"a|$loop|\", \"r|.*|\" ] use_devicesfile = 0 } backup { backup = 0 archive = 0 }"
    pvcreate --yes --config "$lvm_config" "$loop"
    vgcreate --config "$lvm_config" "$vg" "$loop"
    groups+=("$vg")
    lvcreate --yes --config "$lvm_config" --size 1024M --name block "$vg"
    pvdisplay --config "$lvm_config" "$loop" > "$root/osd-$index.pv.txt"
    lvs --config "$lvm_config" --reportformat json --options vg_name,vg_uuid,lv_name,lv_uuid,lv_size "$vg" > "$root/osd-$index.lv.json"
    osd="$root/osd-$index"
    mkdir "$osd"
    ln -s "/dev/$vg/block" "$osd/block"
    osd_uuid=$(uuidgen)
    ceph -c "$config" osd create "$osd_uuid" "$index"
    ceph-osd --mkfs --no-mon-config -c "$config" -i "$index" --osd-data "$osd" --osd-uuid "$osd_uuid"
    ceph -c "$config" osd crush add "osd.$index" 1.0 root=default "host=staged-host-$index"
    ceph-osd -f --no-mon-config -c "$config" -i "$index" --osd-data "$osd" > "$osd/stdout.log" 2>&1 &
    pids+=("$!")
done
for iteration in $(seq 1 60); do
    ceph -c "$config" osd stat --format json > "$root/osd-status.json"
    if jq -e '.num_up_osds == 3 and .num_in_osds == 3' "$root/osd-status.json" >/dev/null; then break; fi
    if [[ "$iteration" == 60 ]]; then printf 'OSDs did not become ready\n' >&2; exit 1; fi
    sleep 1
done
ceph -c "$config" osd pool create stage-d-rbd 8 8 replicated
ceph -c "$config" osd pool set stage-d-rbd size 3
ceph -c "$config" osd pool set stage-d-rbd min_size 2
timeout --kill-after=5 90 rbd -c "$config" pool init stage-d-rbd
cp "$repo/testdata/fixtures/public-small/btrfs-pool/oracle.bin" "$root/tree/evidence.bin"
truncate -s 16M "$root/image.raw"
mkfs.ext4 -q -F -d "$root/tree" "$root/image.raw"
timeout --kill-after=5 90 rbd -c "$config" import --object-size 4096 --sparse-size 4096 "$root/image.raw" stage-d-rbd/evidence
rbd -c "$config" info stage-d-rbd/evidence --format json > "$root/image-info.json"
timeout --kill-after=5 90 rbd -c "$config" export stage-d-rbd/evidence "$root/exported.raw"
cmp "$root/image.raw" "$root/exported.raw"
ceph -c "$config" osd dump --format json > "$root/osdmap.json"
ceph -c "$config" osd getmap -o "$root/osdmap.bin"
sha256sum "$root/image.raw" "$root/exported.raw" "$root/tree/evidence.bin" > "$root/oracles.sha256"
for pid in "${pids[@]}"; do kill -TERM "$pid"; done
for pid in "${pids[@]}"; do wait "$pid" || true; done
pids=()
for vg in "${groups[@]}"; do vgchange --activate n "$vg"; done
groups=()
for device in "${loops[@]}"; do losetup -d "$device"; done
loops=()
sha256sum "$root/"osd-*.raw > "$root/images.sha256"
for path in "$root/"osd-*.raw "$root/image.raw"; do gzip -n -6 -c "$path" > "$path.gz"; done
