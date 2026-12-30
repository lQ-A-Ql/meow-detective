use crate::{proto::meow::structure::primitives::v1 as wire, CommandError};
use domain::structure::{ByteRange, StoragePublication, StorageSelection};
use wire::storage_selection::Publication;

pub fn storage_selection(value: wire::StorageSelection) -> Result<StorageSelection, CommandError> {
    let publication = match value.publication.ok_or_else(super::invalid)? {
        Publication::Automatic(_) => StoragePublication::Automatic,
        Publication::Inspect(_) => StoragePublication::Inspect,
        Publication::Selected(id) => StoragePublication::Selected(id),
    };
    let mut windows = std::collections::BTreeMap::new();
    for window in value.windows {
        let mut ranges = window
            .ranges
            .into_iter()
            .map(|range| ByteRange::new(range.start, range.length).map_err(|_| super::invalid()))
            .collect::<Result<Vec<_>, _>>()?;
        ranges.sort_unstable();
        if windows.insert(window.source_id, ranges).is_some() {
            return Err(super::invalid());
        }
    }
    let selection = StorageSelection {
        publication,
        windows,
    };
    selection.validate().map_err(|_| super::invalid())?;
    Ok(selection)
}

pub(super) fn output(value: &StorageSelection) -> wire::StorageSelection {
    wire::StorageSelection {
        publication: Some(match &value.publication {
            StoragePublication::Automatic => Publication::Automatic(wire::Empty {}),
            StoragePublication::Inspect => Publication::Inspect(wire::Empty {}),
            StoragePublication::Selected(id) => Publication::Selected(id.clone()),
        }),
        windows: value
            .windows
            .iter()
            .map(|(id, ranges)| wire::StorageWindow {
                source_id: id.clone(),
                ranges: ranges
                    .iter()
                    .map(|range| wire::ByteRange {
                        start: range.start(),
                        length: range.length(),
                    })
                    .collect(),
            })
            .collect(),
    }
}
