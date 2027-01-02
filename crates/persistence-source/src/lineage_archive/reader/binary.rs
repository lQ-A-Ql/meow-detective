use domain::evidence_lineage::LineageRelationKind;

use super::super::{Error, Result};

pub(super) fn relation_to_byte(relation: LineageRelationKind) -> u8 {
    match relation {
        LineageRelationKind::ContentDependency => 0,
        LineageRelationKind::RequiredInput => 1,
        LineageRelationKind::SelectedReplica => 2,
        LineageRelationKind::NativeRecovery => 3,
        LineageRelationKind::Observation => 4,
        LineageRelationKind::DeploymentControl => 5,
        LineageRelationKind::Corroboration => 6,
        LineageRelationKind::Conflict => 7,
    }
}

pub(super) fn relation_from_byte(byte: u8, context: &'static str) -> Result<LineageRelationKind> {
    Ok(match byte {
        0 => LineageRelationKind::ContentDependency,
        1 => LineageRelationKind::RequiredInput,
        2 => LineageRelationKind::SelectedReplica,
        3 => LineageRelationKind::NativeRecovery,
        4 => LineageRelationKind::Observation,
        5 => LineageRelationKind::DeploymentControl,
        6 => LineageRelationKind::Corroboration,
        7 => LineageRelationKind::Conflict,
        _ => return Err(Error::Conflict(context)),
    })
}

pub(super) fn write_str(out: &mut Vec<u8>, value: &str, limit_context: &'static str) -> Result<()> {
    write_bytes(out, value.as_bytes(), limit_context)
}

pub(super) fn write_bytes(
    out: &mut Vec<u8>,
    value: &[u8],
    limit_context: &'static str,
) -> Result<()> {
    let len = u32::try_from(value.len()).map_err(|_| Error::Limit(limit_context))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(value);
    Ok(())
}

pub(super) fn take_bytes<'a>(
    cursor: &mut &'a [u8],
    len: usize,
    context: &'static str,
) -> Result<&'a [u8]> {
    if cursor.len() < len {
        return Err(Error::Conflict(context));
    }
    let (head, tail) = cursor.split_at(len);
    *cursor = tail;
    Ok(head)
}

pub(super) fn take_u8(cursor: &mut &[u8], context: &'static str) -> Result<u8> {
    Ok(take_bytes(cursor, 1, context)?[0])
}

pub(super) fn take_u16(cursor: &mut &[u8], context: &'static str) -> Result<u16> {
    let raw: [u8; 2] = take_bytes(cursor, 2, context)?
        .try_into()
        .map_err(|_| Error::Conflict(context))?;
    Ok(u16::from_le_bytes(raw))
}

pub(super) fn take_u32(cursor: &mut &[u8], context: &'static str) -> Result<u32> {
    let raw: [u8; 4] = take_bytes(cursor, 4, context)?
        .try_into()
        .map_err(|_| Error::Conflict(context))?;
    Ok(u32::from_le_bytes(raw))
}

pub(super) fn take_u64(cursor: &mut &[u8], context: &'static str) -> Result<u64> {
    let raw: [u8; 8] = take_bytes(cursor, 8, context)?
        .try_into()
        .map_err(|_| Error::Conflict(context))?;
    Ok(u64::from_le_bytes(raw))
}

pub(super) fn take_str(cursor: &mut &[u8], context: &'static str) -> Result<String> {
    let len = take_u32(cursor, context)? as usize;
    let raw = take_bytes(cursor, len, context)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| Error::Conflict(context))
}
