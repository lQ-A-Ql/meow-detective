set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
fixture="$repo/testdata/fixtures/public-small/lvm-native/analysis-parents"
workspace="$repo/.codex-tmp/analysis-parents-$(date -u +%Y%m%dT%H%M%SZ)-$$"
[[ $EUID == 0 && ! -e "$fixture" ]]
mkdir -p "$workspace/config" "$workspace/files/home/analyst" "$workspace/files/etc" "$fixture"
export TMPDIR="$workspace"
export LVM_SYSTEM_DIR="$workspace/config"
exec > >(tee "$fixture/generation.log") 2>&1
config='backup { backup=0 archive=0 } devices { use_devicesfile=0 } activation { udev_sync=0 udev_rules=0 }'
vg="forensic-analysis-$$"
array="/dev/md/forensic-analysis-$$"
loops=()
vg_owned=false
md_owned=false
cleanup() {
    if [[ "$md_owned" == true ]]; then
        mdadm --stop "$array"
    fi
    if [[ "$vg_owned" == true ]]; then
        vgchange --config "$config" --devices "$devices" -an "$vg"
        vgremove --config "$config" --devices "$devices" -ff -y "$vg"
    fi
    for index in "${!loops[@]}"; do
        device="${loops[$index]}"
        backing=$(losetup --noheadings --output BACK-FILE "$device")
        [[ "$(realpath -e "$backing")" == "$workspace/pv-$index.raw" ]]
        losetup -d "$device"
    done
}
trap cleanup EXIT
for index in 0 1; do
    truncate -s 16M "$workspace/pv-$index.raw"
    loops+=("$(losetup --find --show "$workspace/pv-$index.raw")")
done
devices=$(IFS=,; printf '%s' "${loops[*]}")
pvcreate --config "$config" --devices "$devices" --metadatacopies 1 -y "${loops[0]}"
pvcreate --config "$config" --devices "$devices" --metadatacopies 0 -y "${loops[1]}"
vgcreate --config "$config" --devices "$devices" -s 1M "$vg" "${loops[@]}"
vg_owned=true
lvcreate --config "$config" --devices "$devices" -L 8M -n member0 "$vg" "${loops[0]}"
lvcreate --config "$config" --devices "$devices" -L 8M -n member1 "$vg" "${loops[1]}"
mdadm --create "$array" --run --assume-clean --force \
    --metadata=1.2 --level=0 --raid-devices=2 --chunk=4 \
    --homehost=forensic-fixture --name=analysis-parents "/dev/$vg/member0" "/dev/$vg/member1"
md_owned=true
printf '#1700000000\nwhoami\n#1700000001\nid\n' > "$workspace/files/home/analyst/.bash_history"
printf 'NAME="Analysis fixture"\nID=analysis\nVERSION_ID="1"\n' > "$workspace/files/etc/os-release"
cp "$repo/testdata/fixtures/public-small/mdraid/oracle.bin" "$workspace/files/evidence.bin"
mke2fs -q -F -t ext4 -d "$workspace/files" "$array"
debugfs -R 'cat /home/analyst/.bash_history' "$array" > "$fixture/bash-history.txt"
cmp "$workspace/files/home/analyst/.bash_history" "$fixture/bash-history.txt"
debugfs -R 'cat /etc/os-release' "$array" > "$fixture/os-release.txt"
cmp "$workspace/files/etc/os-release" "$fixture/os-release.txt"
mdadm --detail "$array" > "$fixture/md-detail.txt"
pvs --config "$config" --devices "$devices" --reportformat json -o pv_uuid,pv_name,pv_mda_count "${loops[@]}" > "$fixture/pvs.json"
lvs --config "$config" --devices "$devices" --segments --reportformat json -o lv_uuid,lv_name,seg_start_pe,seg_size_pe,devices "$vg" > "$fixture/lvs.json"
vgs --config "$config" --devices "$devices" --reportformat json -o vg_uuid,vg_seqno,vg_name "$vg" > "$fixture/vgs.json"
sha256sum "$array" > "$fixture/filesystem.sha256"
date -u --iso-8601=seconds > "$fixture/generated-at.txt"
lvm version > "$fixture/tool-versions.txt" 2>&1
mdadm --version >> "$fixture/tool-versions.txt" 2>&1
mke2fs -V >> "$fixture/tool-versions.txt" 2>&1
mdadm --stop "$array"
md_owned=false
vgchange --config "$config" --devices "$devices" -an "$vg"
for index in 0 1; do
    gzip -n -9 -c "$workspace/pv-$index.raw" > "$fixture/pv-$index.raw.gz"
done
(cd "$fixture" && sha256sum pv-*.raw.gz > compressed.sha256)
cp "$repo/testdata/fixtures/public-small/lvm-native/LICENSE-MIT" "$fixture/LICENSE-MIT"
cleanup
loops=()
vg_owned=false
trap - EXIT
