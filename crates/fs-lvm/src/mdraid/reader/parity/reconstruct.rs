use super::{parity_placement, Placement};
use crate::mdraid::recovery::{NativeRecoveryBranch, NativeRecoverySelection};

const GF_POLYNOMIAL: u8 = 0x1d;

#[allow(clippy::too_many_arguments)]
pub(super) fn rebuild(
    level: i32,
    layout: u32,
    n: usize,
    data_disks: usize,
    row: u64,
    target: Placement,
    columns: &[Option<Vec<u8>>],
    output: &mut [u8],
) -> std::io::Result<Option<NativeRecoverySelection>> {
    let data = data_columns(level, layout, n, data_disks, row, columns);
    let missing = data
        .iter()
        .enumerate()
        .filter_map(|(position, bytes)| bytes.is_none().then_some(position))
        .collect::<Vec<_>>();
    match missing.as_slice() {
        [_] => rebuild_one(level, layout, n, row, target, &data, columns, output),
        [first, second] => rebuild_two(
            level, layout, n, row, target, &data, columns, *first, *second, output,
        ),
        _ => Ok(None),
    }
}

fn data_columns(
    level: i32,
    layout: u32,
    n: usize,
    data_disks: usize,
    row: u64,
    columns: &[Option<Vec<u8>>],
) -> Vec<Option<Vec<u8>>> {
    (0..data_disks)
        .map(|position| {
            let placement = parity_placement(level, layout, n, row, position);
            columns.get(placement.column).and_then(Clone::clone)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn rebuild_one(
    level: i32,
    layout: u32,
    n: usize,
    row: u64,
    target: Placement,
    data: &[Option<Vec<u8>>],
    columns: &[Option<Vec<u8>>],
    output: &mut [u8],
) -> std::io::Result<Option<NativeRecoverySelection>> {
    let Some(data_position) = (0..data.len()).find(|position| {
        parity_placement(level, layout, n, row, *position).column == target.column
    }) else {
        return Ok(None);
    };
    if let Some(value) = &data[data_position] {
        output.copy_from_slice(value);
        return Ok(Some(NativeRecoverySelection {
            branch: NativeRecoveryBranch::Direct,
            helper_slots: vec![target.column as u32],
        }));
    }
    if let Some(parity) = columns.get(target.p).and_then(Clone::clone) {
        let mut value = parity;
        let mut helper_slots = vec![target.p as u32];
        for (position, bytes) in data.iter().enumerate() {
            if position != data_position {
                if let Some(bytes) = bytes {
                    xor_assign(&mut value, bytes);
                    helper_slots
                        .push(parity_placement(level, layout, n, row, position).column as u32);
                }
            }
        }
        output.copy_from_slice(&value);
        return Ok(Some(NativeRecoverySelection {
            branch: if level == 6 {
                NativeRecoveryBranch::Raid6P
            } else {
                NativeRecoveryBranch::Xor
            },
            helper_slots,
        }));
    }
    if level != 6 {
        return Ok(None);
    }
    let Some(q_slot) = target.q else {
        return Ok(None);
    };
    let Some(q) = columns.get(q_slot).and_then(Clone::clone) else {
        return Ok(None);
    };
    let exponent = parity_placement(level, layout, n, row, data_position).q_exponent;
    let mut syndrome = q;
    let mut helper_slots = vec![q_slot as u32];
    for (position, bytes) in data.iter().enumerate() {
        if position != data_position {
            if let Some(bytes) = bytes {
                let exponent = parity_placement(level, layout, n, row, position).q_exponent;
                xor_assign(&mut syndrome, &mul_bytes(bytes, gf_pow(exponent)));
                helper_slots.push(parity_placement(level, layout, n, row, position).column as u32);
            }
        }
    }
    output.copy_from_slice(&div_bytes(&syndrome, gf_pow(exponent)));
    Ok(Some(NativeRecoverySelection {
        branch: NativeRecoveryBranch::Raid6Q,
        helper_slots,
    }))
}

#[allow(clippy::too_many_arguments)]
fn rebuild_two(
    level: i32,
    layout: u32,
    n: usize,
    row: u64,
    target: Placement,
    data: &[Option<Vec<u8>>],
    columns: &[Option<Vec<u8>>],
    first: usize,
    second: usize,
    output: &mut [u8],
) -> std::io::Result<Option<NativeRecoverySelection>> {
    if level != 6 {
        return Ok(None);
    }
    let Some(mut p_syndrome) = columns.get(target.p).and_then(Clone::clone) else {
        return Ok(None);
    };
    let Some(q_slot) = target.q else {
        return Ok(None);
    };
    let Some(mut q_syndrome) = columns.get(q_slot).and_then(Clone::clone) else {
        return Ok(None);
    };
    let mut helper_slots = vec![target.p as u32, q_slot as u32];
    for (position, bytes) in data.iter().enumerate() {
        if position == first || position == second {
            continue;
        }
        if let Some(bytes) = bytes {
            xor_assign(&mut p_syndrome, bytes);
            let exponent = parity_placement(level, layout, n, row, position).q_exponent;
            xor_assign(&mut q_syndrome, &mul_bytes(bytes, gf_pow(exponent)));
            helper_slots.push(parity_placement(level, layout, n, row, position).column as u32);
        }
    }
    let first_placement = parity_placement(level, layout, n, row, first);
    let second_placement = parity_placement(level, layout, n, row, second);
    let first_coefficient = gf_pow(first_placement.q_exponent);
    let second_coefficient = gf_pow(second_placement.q_exponent);
    let first_value = div_bytes(
        &xor_bytes(&q_syndrome, &mul_bytes(&p_syndrome, second_coefficient)),
        first_coefficient ^ second_coefficient,
    );
    let second_value = xor_bytes(&p_syndrome, &first_value);
    let selected = if target.column == first_placement.column {
        &first_value
    } else if target.column == second_placement.column {
        &second_value
    } else {
        return Ok(None);
    };
    output.copy_from_slice(selected);
    Ok(Some(NativeRecoverySelection {
        branch: NativeRecoveryBranch::Raid6Pq,
        helper_slots,
    }))
}

fn xor_assign(target: &mut [u8], source: &[u8]) {
    for (target, source) in target.iter_mut().zip(source) {
        *target ^= source;
    }
}

fn xor_bytes(left: &[u8], right: &[u8]) -> Vec<u8> {
    let mut output = left.to_vec();
    xor_assign(&mut output, right);
    output
}

fn mul_bytes(bytes: &[u8], coefficient: u8) -> Vec<u8> {
    bytes
        .iter()
        .map(|byte| gf_mul(*byte, coefficient))
        .collect()
}

fn div_bytes(bytes: &[u8], coefficient: u8) -> Vec<u8> {
    let inverse = gf_inv(coefficient);
    bytes.iter().map(|byte| gf_mul(*byte, inverse)).collect()
}

fn gf_mul(mut left: u8, mut right: u8) -> u8 {
    let mut product = 0u8;
    for _ in 0..8 {
        if right & 1 != 0 {
            product ^= left;
        }
        let high = left & 0x80;
        left <<= 1;
        if high != 0 {
            left ^= GF_POLYNOMIAL;
        }
        right >>= 1;
    }
    product
}

fn gf_pow(mut exponent: usize) -> u8 {
    let mut value = 1u8;
    let mut base = 2u8;
    while exponent > 0 {
        if exponent & 1 != 0 {
            value = gf_mul(value, base);
        }
        base = gf_mul(base, base);
        exponent >>= 1;
    }
    value
}

fn gf_inv(value: u8) -> u8 {
    let mut result = 1u8;
    for _ in 0..254 {
        result = gf_mul(result, value);
    }
    result
}
