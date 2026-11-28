set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
fixture="$repo/testdata/fixtures/public-small/lvm-native/mdraid-cross-pv-ext4"
workspace="$repo/.codex-tmp/g05-lvm-md-cross-pv-$(date -u +%Y%m%dT%H%M%SZ)-$$"
if [[ $EUID != 0 || -e "$fixture" || -e "$workspace" ]]; then
    printf 'Run as root with new fixture and workspace paths\n' >&2
    exit 1
fi
for command in lvm mdadm mke2fs debugfs e2fsck dumpe2fs jq losetup dmsetup gzip; do
    command -v "$command" > /dev/null
done
mkdir -p "$workspace/config" "$workspace/files" "$workspace/publish"
export TMPDIR="$workspace"
export LVM_SYSTEM_DIR="$workspace/config"
output="$workspace/publish"
config='backup { backup=0 archive=0 } devices { use_devicesfile=0 } activation { udev_sync=0 udev_rules=0 }'
vg="forensic-cross-pv-$$"
array="/dev/md/forensic-cross-pv-$$"
loops=()
vg_owned=false
md_owned=false
exec 3>&1 4>&2
exec > >(tee "$workspace/generation.log") 2>&1
logger_pid=$!
set -x

cleanup() {
    if [[ "$md_owned" == true ]]; then
        if ! mdadm --stop "$array"; then
            printf 'Cannot stop owned array; retaining its VG and loops: %s\n' "$array" >&2
            return 1
        fi
        md_owned=false
    fi
    if [[ "$vg_owned" == true ]]; then
        if ! vgchange --config "$config" --devices "$devices" -an "$vg"; then
            return 1
        fi
        if ! vgremove --config "$config" --devices "$devices" -ff -y "$vg"; then
            return 1
        fi
        vg_owned=false
    fi
    for index in "${!loops[@]}"; do
        device="${loops[$index]}"
        backing=$(losetup --noheadings --output BACK-FILE "$device")
        if [[ "$(realpath -e "$backing")" != "$workspace/pv-$index.raw" ]]; then
            printf 'Owned loop backing file changed: %s\n' "$device" >&2
            return 1
        fi
        if ! losetup -d "$device"; then
            return 1
        fi
    done
    loops=()
}
on_exit() {
    status=$?
    trap - EXIT
    if ! cleanup; then
        status=1
    fi
    exit "$status"
}
trap on_exit EXIT

date -u --iso-8601=seconds > "$output/generated-at.txt"
uname -a > "$output/tool-versions.txt"
lvm version >> "$output/tool-versions.txt" 2>&1
mdadm --version >> "$output/tool-versions.txt" 2>&1
mke2fs -V >> "$output/tool-versions.txt" 2>&1
debugfs -V >> "$output/tool-versions.txt" 2>&1
losetup --version >> "$output/tool-versions.txt"
dmsetup version >> "$output/tool-versions.txt" 2>&1
modprobe dm_mod
modprobe raid0
for index in 0 1; do
    truncate -s 32M "$workspace/pv-$index.raw"
    loops+=("$(losetup --find --show "$workspace/pv-$index.raw")")
done
devices="${loops[0]},${loops[1]}"
printf 'VG=%s\nMD=%s\nPV0=%s\nPV1=%s\n' \
    "$vg" "$array" "${loops[0]}" "${loops[1]}" > "$workspace/ownership.txt"
pvcreate --config "$config" --devices "$devices" --metadatacopies 1 -y "${loops[0]}"
pvcreate --config "$config" --devices "$devices" --metadatacopies 0 -y "${loops[1]}"
vgcreate --config "$config" --devices "$devices" -s 1M "$vg" "${loops[@]}"
vg_owned=true
lvcreate --config "$config" --devices "$devices" --type linear -l 8 -n member0 "$vg" "${loops[0]}:0-7"
lvextend --config "$config" --devices "$devices" --type linear -l +8 "$vg/member0" "${loops[1]}:0-7"
lvcreate --config "$config" --devices "$devices" --type linear -l 8 -n member1 "$vg" "${loops[1]}:8-15"
lvextend --config "$config" --devices "$devices" --type linear -l +8 "$vg/member1" "${loops[0]}:8-15"

pvs --config "$config" --devices "$devices" --units b --nosuffix --reportformat json \
    -o pv_name,pv_uuid,pv_mda_count,dev_size,pv_size,pe_start,pv_pe_count "${loops[@]}" > "$output/pvs.json"
vgs --config "$config" --devices "$devices" --units b --nosuffix --reportformat json \
    -o vg_name,vg_uuid,vg_seqno,vg_extent_size,pv_count,lv_count "$vg" > "$output/vgs.json"
lvs --config "$config" --devices "$devices" --segments --units b --nosuffix --reportformat json \
    -o lv_name,lv_uuid,lv_size,segtype,seg_start,seg_size,seg_start_pe,seg_size_pe,devices \
    "$vg" > "$output/lvs.json"
jq -e --arg first "${loops[0]}" --arg second "${loops[1]}" '
    [.report[0].seg[] | {
        lv_name, segtype, start: (.seg_start_pe | tonumber),
        size: (.seg_size_pe | tonumber), bytes: (.lv_size | tonumber), devices
    }] | sort_by(.lv_name, .start) == [
        {lv_name:"member0", segtype:"linear", start:0, size:8, bytes:16777216, devices:($first + "(0)")},
        {lv_name:"member0", segtype:"linear", start:8, size:8, bytes:16777216, devices:($second + "(0)")},
        {lv_name:"member1", segtype:"linear", start:0, size:8, bytes:16777216, devices:($second + "(8)")},
        {lv_name:"member1", segtype:"linear", start:8, size:8, bytes:16777216, devices:($first + "(8)")}
    ]' "$output/lvs.json"
vgcfgbackup --config "$config" --devices "$devices" -f "$output/vg-metadata.txt" "$vg"
for index in 0 1; do
    dmsetup table "/dev/$vg/member$index" > "$output/member-$index.dm-table.txt"
done

printf 'DEVICE /dev/%s/member0 /dev/%s/member1\nAUTO -all\n' "$vg" "$vg" > "$workspace/mdadm.conf"
mdadm --create "$array" --config="$workspace/mdadm.conf" --run --assume-clean --force \
    --metadata=1.2 --level=0 --raid-devices=2 --chunk=4 --data-offset=1M \
    --homehost=forensic-fixture --name=cross-pv-ext4 "/dev/$vg/member0" "/dev/$vg/member1"
md_owned=true
array_name=$(basename "$(readlink -f "$array")")
sys="/sys/class/block/$array_name/md"
md_size=$(blockdev --getsize64 "$array")
[[ "$md_size" == 31457280 ]]
for index in 0 1; do
    member=$(lsblk --nodeps --noheadings --output KNAME "/dev/$vg/member$index")
    [[ "$(cat "$sys/dev-$member/offset")" == 2048 ]]
    [[ "$(blockdev --getsize64 "/dev/$vg/member$index")" == 16777216 ]]
done

LC_ALL=C seq -f 'cross-pv-evidence-%08g' 0 786431 > "$workspace/files/evidence.bin"
[[ "$(stat -c %s "$workspace/files/evidence.bin")" == 21233664 ]]
mke2fs -F -t ext4 -b 1024 -m 0 -L CROSS_PV_MD \
    -E lazy_itable_init=0,lazy_journal_init=0 -d "$workspace/files" "$array" \
    > "$output/mke2fs.txt" 2>&1
blockdev --flushbufs "$array"
e2fsck -fn "$array" > "$output/e2fsck.txt" 2>&1
dumpe2fs -h "$array" > "$output/ext4-superblock.txt" 2>&1
debugfs -R 'stat /evidence.bin' "$array" > "$output/evidence-stat.txt" 2>&1
debugfs -R 'cat /evidence.bin' "$array" > "$workspace/evidence-readback.bin" 2> "$output/debugfs-readback.txt"
cmp "$workspace/files/evidence.bin" "$workspace/evidence-readback.bin"
dd if="$array" of="$workspace/md-readback.raw" bs=1M status=none conv=fsync
[[ "$(stat -c %s "$workspace/md-readback.raw")" == "$md_size" ]]
boundary=$((14 * 1024 * 1024))
boundary_start=$((boundary - 8193))
boundary_length=16386
dd if="$array" of="$output/md-boundary.bin" bs=64K iflag=skip_bytes,count_bytes \
    skip="$boundary_start" count="$boundary_length" status=none
for index in 0 1; do
    dd if="/dev/$vg/member$index" of="$output/member-$index.boundary.bin" bs=64K \
        iflag=skip_bytes,count_bytes skip=8380415 count="$boundary_length" status=none
    mdadm --examine "/dev/$vg/member$index" > "$output/member-$index.examine.txt"
done
mdadm --detail "$array" > "$output/md-detail.txt"
mdadm --detail --export "$array" > "$output/md-export.txt"
(
    cd "$workspace"
    sha256sum md-readback.raw > "$output/md-readback.sha256"
    sha256sum evidence-readback.bin > "$output/evidence-readback.sha256"
)
(
    cd "$workspace/files"
    sha256sum evidence.bin > "$output/files.sha256"
)
jq -n --argjson md_bytes "$md_size" --argjson start "$boundary_start" \
    --argjson length "$boundary_length" '{
        pv_bytes:33554432, pe_start_bytes:1048576, extent_bytes:1048576,
        member_bytes:16777216, member_segment_boundary_bytes:8388608,
        md_metadata:"1.2", md_level:0, md_chunk_bytes:4096,
        member_data_offset_bytes:1048576, md_bytes:$md_bytes,
        md_segment_boundary_bytes:14680064,
        md_member_segment_boundary_bytes:[14680064,14684160], evidence_bytes:21233664,
        md_boundary_range:{start:$start, length:$length},
        member_boundary_range:{start:8380415, length:$length}
    }' > "$output/geometry.json"

mdadm --stop "$array"
md_owned=false
vgchange --config "$config" --devices "$devices" -an "$vg"
for index in 0 1; do
    gzip -n -9 -c "$workspace/pv-$index.raw" > "$output/pv-$index.raw.gz"
done
gzip -n -9 -c "$workspace/md-readback.raw" > "$output/md-readback.raw.gz"
(
    cd "$workspace"
    sha256sum pv-0.raw pv-1.raw > "$output/images.sha256"
)
(
    cd "$output"
    sha256sum md-boundary.bin member-0.boundary.bin member-1.boundary.bin > boundaries.sha256
    sha256sum pv-0.raw.gz pv-1.raw.gz md-readback.raw.gz > compressed.sha256
)
cleanup
trap - EXIT
set +x
printf 'Native creation, full MD readback, file comparison and resource cleanup passed\n'
exec 1>&3 2>&4
wait "$logger_pid"
exec 3>&- 4>&-
cp "$workspace/generation.log" "$output/generation.log"
mkdir "$fixture"
cp -a "$output/." "$fixture/"
printf 'Fixture: %s\nWorkspace: %s\n' "$fixture" "$workspace"
